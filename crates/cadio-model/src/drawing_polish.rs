//! Workshop drawing polish types: orthographic break views and associative BOM callout balloons.
//!
//! These pure-data types extend `cadio_model::drawing` with backward-compatible (`#[serde(default)]`)
//! break-view interval declarations and BOM balloon validation helpers.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::drawing::{AnnotationGeometry, DrawingAnnotation, DrawingError};

/// Axis shortened by an orthographic break interval.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum BreakOrientation {
    /// Shortens horizontal span along the view's `x` axis with vertical break lines.
    #[default]
    Horizontal,
    /// Shortens vertical span along the view's `y` axis with horizontal break lines.
    Vertical,
}

impl BreakOrientation {
    /// Canonical snake_case word used in commands and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// Visual break-line stroke style drawn at both sides of a collapsed break gap.
#[derive(
    Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord,
)]
pub enum BreakStyle {
    /// ISO 128 long-break polyline with a central triangular jog.
    #[default]
    Zigzag,
    /// Tubular / cylindrical shaft S-curve break strokes.
    SCurve,
}

impl BreakStyle {
    /// Canonical snake_case word used in commands and diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Zigzag => "zigzag",
            Self::SCurve => "s_curve",
        }
    }
}

/// One span removed from an orthographic view along a principal axis.
///
/// The span `(start_mm, end_mm)` is stated in unshortened view millimetres and collapsed down to
/// `gap_mm` (`0 < gap_mm < end_mm - start_mm`), shifting downstream coordinates by
/// `-((end_mm - start_mm) - gap_mm)`.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub struct BreakInterval {
    /// Axis shortened by this interval (`Horizontal` shortens `x`, `Vertical` shortens `y`).
    #[serde(default)]
    pub orientation: BreakOrientation,
    /// Lower bound of the removed span in unshortened view millimetres.
    pub start_mm: f64,
    /// Upper bound of the removed span in unshortened view millimetres.
    pub end_mm: f64,
    /// Residual paper gap between the left/right or bottom/top break strokes, in view millimetres.
    pub gap_mm: f64,
    /// Break-line style drawn along both sides of the gap.
    #[serde(default)]
    pub style: BreakStyle,
}

impl BreakInterval {
    /// Construct a horizontal break interval shortening the view's `x` span.
    pub const fn horizontal(start_mm: f64, end_mm: f64, gap_mm: f64, style: BreakStyle) -> Self {
        Self {
            orientation: BreakOrientation::Horizontal,
            start_mm,
            end_mm,
            gap_mm,
            style,
        }
    }

    /// Construct a vertical break interval shortening the view's `y` span.
    pub const fn vertical(start_mm: f64, end_mm: f64, gap_mm: f64, style: BreakStyle) -> Self {
        Self {
            orientation: BreakOrientation::Vertical,
            start_mm,
            end_mm,
            gap_mm,
            style,
        }
    }

    /// The coordinate shortening applied to points past `end_mm`: `(end_mm - start_mm) - gap_mm`.
    pub fn shortening_mm(self) -> f64 {
        (self.end_mm - self.start_mm) - self.gap_mm
    }

    /// Validate numeric bounds for a single break interval.
    pub fn validate(&self, view: &str) -> Result<(), DrawingError> {
        if !self.start_mm.is_finite() || !self.end_mm.is_finite() || !self.gap_mm.is_finite() {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: "break interval bounds and gap must be finite".to_owned(),
            });
        }
        if self.start_mm >= self.end_mm {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "break start_mm ({}) must be strictly less than end_mm ({})",
                    self.start_mm, self.end_mm
                ),
            });
        }
        if self.gap_mm <= 0.0 {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!("break gap_mm ({}) must be greater than zero", self.gap_mm),
            });
        }
        let span = self.end_mm - self.start_mm;
        if self.gap_mm >= span {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "break gap_mm ({}) must be strictly less than removed span ({span})",
                    self.gap_mm
                ),
            });
        }
        Ok(())
    }
}

/// Named grouping of break intervals along one orthographic orientation.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Debug, PartialEq)]
pub struct BreakViewSpec {
    pub orientation: BreakOrientation,
    pub intervals: Vec<BreakInterval>,
}

impl BreakViewSpec {
    /// Construct a break specification aligning every interval to `orientation`.
    pub fn new(
        orientation: BreakOrientation,
        intervals: impl IntoIterator<Item = BreakInterval>,
    ) -> Self {
        let intervals = intervals
            .into_iter()
            .map(|mut interval| {
                interval.orientation = orientation;
                interval
            })
            .collect();
        Self {
            orientation,
            intervals,
        }
    }

    /// Validate all intervals in this break specification.
    pub fn validate(&self, view: &str) -> Result<(), DrawingError> {
        for interval in &self.intervals {
            if interval.orientation != self.orientation {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "break interval orientation `{}` does not match spec orientation `{}`",
                        interval.orientation.as_str(),
                        self.orientation.as_str()
                    ),
                });
            }
        }
        validate_break_intervals(view, &self.intervals)
    }
}

/// Validate a sequence of orthographic break intervals: every interval must have
/// `start_mm < end_mm`, `0 < gap_mm < end_mm - start_mm`, and intervals of each orientation must
/// appear in strictly increasing, non-overlapping order.
pub fn validate_break_intervals(view: &str, breaks: &[BreakInterval]) -> Result<(), DrawingError> {
    let mut prev_horizontal: Option<BreakInterval> = None;
    let mut prev_vertical: Option<BreakInterval> = None;

    for interval in breaks {
        interval.validate(view)?;
        let prev = match interval.orientation {
            BreakOrientation::Horizontal => &mut prev_horizontal,
            BreakOrientation::Vertical => &mut prev_vertical,
        };
        if let Some(previous) = *prev {
            if interval.start_mm < previous.start_mm {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "{} break intervals must be sorted by start_mm ({} follows {})",
                        interval.orientation.as_str(),
                        interval.start_mm,
                        previous.start_mm
                    ),
                });
            }
            if interval.start_mm <= previous.end_mm + 1e-9 {
                return Err(DrawingError::InvalidBreak {
                    view: view.to_owned(),
                    reason: format!(
                        "overlapping {} break intervals [{}, {}] and [{}, {}]",
                        interval.orientation.as_str(),
                        previous.start_mm,
                        previous.end_mm,
                        interval.start_mm,
                        interval.end_mm
                    ),
                });
            }
        }
        *prev = Some(*interval);
    }
    Ok(())
}

/// Insert `interval` into an existing slice of breaks in canonical sorted order, refusing
/// invalid bounds or any overlap with an existing break of the same orientation.
pub fn insert_break_interval(
    view: &str,
    existing: &[BreakInterval],
    interval: BreakInterval,
) -> Result<Vec<BreakInterval>, DrawingError> {
    interval.validate(view)?;
    for current in existing {
        if current.orientation == interval.orientation
            && !(interval.end_mm + 1e-9 < current.start_mm
                || current.end_mm + 1e-9 < interval.start_mm)
        {
            return Err(DrawingError::InvalidBreak {
                view: view.to_owned(),
                reason: format!(
                    "overlapping {} break intervals [{}, {}] and [{}, {}]",
                    interval.orientation.as_str(),
                    current.start_mm,
                    current.end_mm,
                    interval.start_mm,
                    interval.end_mm
                ),
            });
        }
    }
    let mut next = existing.to_vec();
    next.push(interval);
    next.sort_by(|a, b| {
        a.orientation
            .cmp(&b.orientation)
            .then_with(|| a.start_mm.total_cmp(&b.start_mm))
            .then_with(|| a.end_mm.total_cmp(&b.end_mm))
    });
    validate_break_intervals(view, &next)?;
    Ok(next)
}

/// Validate fields of an [`crate::drawing::AnnotationGeometry::BomBalloon`].
pub(crate) fn validate_bom_balloon(
    anchor_mm: [f64; 2],
    center_mm: [f64; 2],
    radius_mm: f64,
    item_number: u32,
    occurrence_id: &str,
    definition_id: &str,
) -> Result<(), DrawingError> {
    if !anchor_mm.iter().all(|v| v.is_finite()) {
        return Err(DrawingError::NonFinite {
            what: "BOM balloon anchor",
        });
    }
    if !center_mm.iter().all(|v| v.is_finite()) {
        return Err(DrawingError::NonFinite {
            what: "BOM balloon center",
        });
    }
    if !radius_mm.is_finite() || radius_mm <= 0.0 {
        return Err(DrawingError::NotPositive {
            what: "BOM balloon radius",
        });
    }
    if item_number == 0 {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon item_number must be >= 1".to_owned(),
        });
    }
    if occurrence_id.trim().is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon occurrence_id cannot be empty".to_owned(),
        });
    }
    if definition_id.trim().is_empty() {
        return Err(DrawingError::InvalidBalloonTarget {
            occurrence: occurrence_id.to_owned(),
            reason: "BOM balloon definition_id cannot be empty".to_owned(),
        });
    }
    Ok(())
}

/// Axis-aligned bounding box in view or sheet millimetres used for deterministic dimension,
/// balloon, and view collision avoidance.
#[derive(Serialize, Deserialize, JsonSchema, Clone, Copy, Debug, PartialEq)]
pub struct DimensionBox2D {
    pub min_mm: [f64; 2],
    pub max_mm: [f64; 2],
}

impl DimensionBox2D {
    /// Construct a normalized axis-aligned box from two opposite corners.
    pub fn from_corners(a: [f64; 2], b: [f64; 2]) -> Self {
        Self {
            min_mm: [a[0].min(b[0]), a[1].min(b[1])],
            max_mm: [a[0].max(b[0]), a[1].max(b[1])],
        }
    }

    /// Construct an axis-aligned box from center coordinates and full `(width, height)`.
    pub fn from_center_extent(center_mm: [f64; 2], width_mm: f64, height_mm: f64) -> Self {
        let hw = 0.5 * width_mm.abs();
        let hh = 0.5 * height_mm.abs();
        Self {
            min_mm: [center_mm[0] - hw, center_mm[1] - hh],
            max_mm: [center_mm[0] + hw, center_mm[1] + hh],
        }
    }

    /// Return `true` when this box overlaps `other` after inflating by `margin_mm`.
    pub fn intersects_with_margin(&self, other: &Self, margin_mm: f64) -> bool {
        let m = margin_mm.max(0.0);
        self.min_mm[0] - m < other.max_mm[0]
            && self.max_mm[0] + m > other.min_mm[0]
            && self.min_mm[1] - m < other.max_mm[1]
            && self.max_mm[1] + m > other.min_mm[1]
    }

    /// Return the Euclidean separation between two boxes (`0.0` when overlapping or touching).
    pub fn clearance_to(&self, other: &Self) -> f64 {
        let dx = (other.min_mm[0] - self.max_mm[0])
            .max(self.min_mm[0] - other.max_mm[0])
            .max(0.0);
        let dy = (other.min_mm[1] - self.max_mm[1])
            .max(self.min_mm[1] - other.max_mm[1])
            .max(0.0);
        dx.hypot(dy)
    }

    /// Return the positive area of intersection between two boxes (`0.0` when disjoint).
    pub fn overlap_area(&self, other: &Self) -> f64 {
        let ox =
            (self.max_mm[0].min(other.max_mm[0]) - self.min_mm[0].max(other.min_mm[0])).max(0.0);
        let oy =
            (self.max_mm[1].min(other.max_mm[1]) - self.min_mm[1].max(other.min_mm[1])).max(0.0);
        ox * oy
    }
}

fn normalized_scale(view_scale: f64) -> f64 {
    if view_scale.is_finite() && view_scale > 1e-6 {
        view_scale
    } else {
        1.0
    }
}

fn estimate_label_width(label: &str, scale: f64) -> f64 {
    let char_count = label.chars().count().max(4) as f64;
    (char_count * 2.1 + 2.4) / scale
}

/// Conservative label/callout bounding box in view millimetres for a [`DrawingAnnotation`],
/// accounting for `view_scale` so physical paper text spacing stays collision-free at any scale.
pub fn annotation_label_box(
    annotation: &DrawingAnnotation,
    view_scale: f64,
) -> Option<DimensionBox2D> {
    let scale = normalized_scale(view_scale);
    let text_h = 3.2 / scale;
    let override_label = annotation.label_override.as_deref();

    match &annotation.geometry {
        AnnotationGeometry::Linear {
            start_mm,
            end_mm,
            offset_mm,
            value_mm,
            label,
        } => {
            let text = override_label
                .or_else(|| (!label.trim().is_empty()).then_some(label.as_str()))
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{value_mm:.2}"));
            let dx = end_mm[0] - start_mm[0];
            let dy = end_mm[1] - start_mm[1];
            let len = dx.hypot(dy);
            let center = if len > 1e-9 {
                let nx = -dy / len;
                let ny = dx / len;
                let mid = [
                    0.5 * (start_mm[0] + end_mm[0]),
                    0.5 * (start_mm[1] + end_mm[1]),
                ];
                let signed = (offset_mm[0] - mid[0]) * nx + (offset_mm[1] - mid[1]) * ny;
                [mid[0] + nx * signed, mid[1] + ny * signed]
            } else {
                *offset_mm
            };
            let w = estimate_label_width(&text, scale);
            let h = text_h * 1.7;
            Some(DimensionBox2D::from_center_extent(center, w, h))
        }
        AnnotationGeometry::Diameter {
            center_mm,
            radius_mm,
            leader_angle,
            value_mm,
            label,
        }
        | AnnotationGeometry::Radius {
            center_mm,
            radius_mm,
            leader_angle,
            value_mm,
            label,
        } => {
            let text = override_label
                .or_else(|| (!label.trim().is_empty()).then_some(label.as_str()))
                .map(str::to_owned)
                .unwrap_or_else(|| format!("Ø{value_mm:.2}"));
            let dir = [leader_angle.cos(), leader_angle.sin()];
            let knee_dist = radius_mm.abs() + text_h * 2.4;
            let knee = [
                center_mm[0] + knee_dist * dir[0],
                center_mm[1] + knee_dist * dir[1],
            ];
            let w = estimate_label_width(&text, scale);
            let h = text_h * 1.7;
            let sign = if dir[0] >= 0.0 { 1.0 } else { -1.0 };
            let center = [knee[0] + sign * 0.5 * w, knee[1]];
            Some(DimensionBox2D::from_center_extent(center, w, h))
        }
        AnnotationGeometry::Angular {
            vertex_mm,
            start_mm,
            end_mm,
            label,
            ..
        } => {
            let text = override_label.unwrap_or(label.as_str());
            let w = estimate_label_width(text, scale);
            let center = [
                (vertex_mm[0] + start_mm[0] + end_mm[0]) / 3.0,
                (vertex_mm[1] + start_mm[1] + end_mm[1]) / 3.0,
            ];
            Some(DimensionBox2D::from_center_extent(center, w, text_h * 1.7))
        }
        AnnotationGeometry::Chamfer {
            start_mm,
            end_mm,
            label,
            ..
        } => {
            let text = override_label.unwrap_or(label.as_str());
            let w = estimate_label_width(text, scale);
            let center = [
                0.5 * (start_mm[0] + end_mm[0]),
                0.5 * (start_mm[1] + end_mm[1]),
            ];
            Some(DimensionBox2D::from_center_extent(center, w, text_h * 1.7))
        }
        AnnotationGeometry::LeaderNote { knee_mm, text, .. } => {
            let w = estimate_label_width(override_label.unwrap_or(text.as_str()), scale);
            let center = [knee_mm[0] + 0.5 * w, knee_mm[1]];
            Some(DimensionBox2D::from_center_extent(center, w, text_h * 1.7))
        }
        AnnotationGeometry::BomBalloon {
            center_mm,
            radius_mm,
            ..
        } => Some(DimensionBox2D::from_center_extent(
            *center_mm,
            2.0 * radius_mm.abs(),
            2.0 * radius_mm.abs(),
        )),
        AnnotationGeometry::CenterMark { .. } => None,
    }
}

/// Choose a deterministic, collision-avoiding linear dimension `offset_mm` in view millimetres.
///
/// The dimension line is placed outside `view_bounds_mm` along the outward normal of
/// `(start_mm -> end_mm)` and stepped further outward whenever its text box would collide with
/// any existing annotation (linear/diameter/radius dimensions, notes, or BOM balloons).
pub fn resolve_linear_dimension_offset(
    start_mm: [f64; 2],
    end_mm: [f64; 2],
    view_bounds_mm: ([f64; 2], [f64; 2]),
    existing: &[DrawingAnnotation],
    view_scale: f64,
) -> [f64; 2] {
    let scale = normalized_scale(view_scale);
    let dx = end_mm[0] - start_mm[0];
    let dy = end_mm[1] - start_mm[1];
    let len = dx.hypot(dy);
    let mid = [
        0.5 * (start_mm[0] + end_mm[0]),
        0.5 * (start_mm[1] + end_mm[1]),
    ];
    if !len.is_finite() || len <= 1e-9 {
        return [mid[0], mid[1] + 10.0 / scale];
    }

    let mut nx = -dy / len;
    let mut ny = dx / len;
    let (lo, hi) = view_bounds_mm;
    let vc = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
    let rel_dot = (mid[0] - vc[0]) * nx + (mid[1] - vc[1]) * ny;
    if rel_dot < -1e-6 || (rel_dot.abs() <= 1e-6 && (ny < -1e-6 || (ny.abs() <= 1e-6 && nx < 0.0)))
    {
        nx = -nx;
        ny = -ny;
    }

    let existing_boxes: Vec<DimensionBox2D> = existing
        .iter()
        .filter_map(|ann| annotation_label_box(ann, scale))
        .collect();
    let corners = [
        [lo[0], lo[1]],
        [hi[0], lo[1]],
        [lo[0], hi[1]],
        [hi[0], hi[1]],
    ];
    let base_clearance = 10.0 / scale;
    let step_mm = 7.5 / scale;
    let margin = 2.0 / scale;

    let try_side = |snx: f64, sny: f64, tiers: usize| -> Option<[f64; 2]> {
        let extra_proj = corners
            .iter()
            .map(|c| ((c[0] - mid[0]) * snx + (c[1] - mid[1]) * sny).max(0.0))
            .fold(0.0_f64, f64::max);
        for tier in 0..tiers {
            let dist = extra_proj + base_clearance + (tier as f64) * step_mm;
            let offset_mm = [mid[0] + snx * dist, mid[1] + sny * dist];
            let probe = DrawingAnnotation::new(AnnotationGeometry::Linear {
                start_mm,
                end_mm,
                offset_mm,
                value_mm: len,
                label: format!("{len:.2}"),
            });
            let Some(cand_box) = annotation_label_box(&probe, scale) else {
                return Some(offset_mm);
            };
            if !existing_boxes
                .iter()
                .any(|other| cand_box.intersects_with_margin(other, margin))
            {
                return Some(offset_mm);
            }
        }
        None
    };

    if let Some(found) = try_side(nx, ny, 16) {
        return found;
    }
    if let Some(found) = try_side(-nx, -ny, 8) {
        return found;
    }
    let extra_proj = corners
        .iter()
        .map(|c| ((c[0] - mid[0]) * nx + (c[1] - mid[1]) * ny).max(0.0))
        .fold(0.0_f64, f64::max);
    let fallback_dist = extra_proj + base_clearance + 16.0 * step_mm;
    [mid[0] + nx * fallback_dist, mid[1] + ny * fallback_dist]
}

fn angular_distance(a: f64, b: f64) -> f64 {
    let diff = (a - b).rem_euclid(std::f64::consts::TAU);
    diff.min(std::f64::consts::TAU - diff)
}

/// Choose a deterministic, collision-avoiding leader angle (in radians) for a circular diameter
/// callout so dense bores, tolerances, and BOM balloons never stack their leaders or text.
pub fn resolve_diameter_leader_angle(
    center_mm: [f64; 2],
    radius_mm: f64,
    view_bounds_mm: ([f64; 2], [f64; 2]),
    existing: &[DrawingAnnotation],
    view_scale: f64,
) -> f64 {
    let scale = normalized_scale(view_scale);
    let (lo, hi) = view_bounds_mm;
    let vc = [0.5 * (lo[0] + hi[0]), 0.5 * (lo[1] + hi[1])];
    let outward = [center_mm[0] - vc[0], center_mm[1] - vc[1]];
    let preferred_angle = if outward[0].hypot(outward[1]) > 1e-6 {
        outward[1].atan2(outward[0])
    } else {
        std::f64::consts::FRAC_PI_4
    };

    const CANDIDATE_DEGREES: [f64; 16] = [
        45.0, 135.0, -45.0, -135.0, 22.5, 157.5, -22.5, -157.5, 67.5, 112.5, -67.5, -112.5, 10.0,
        170.0, -10.0, -170.0,
    ];
    let mut candidates: Vec<f64> = CANDIDATE_DEGREES
        .iter()
        .map(|deg| deg.to_radians())
        .collect();
    candidates.sort_by(|a, b| {
        angular_distance(*a, preferred_angle)
            .total_cmp(&angular_distance(*b, preferred_angle))
            .then_with(|| a.total_cmp(b))
    });

    let existing_boxes: Vec<DimensionBox2D> = existing
        .iter()
        .filter_map(|ann| annotation_label_box(ann, scale))
        .collect();
    let nearby_angles: Vec<f64> = existing
        .iter()
        .filter_map(|ann| match ann.geometry {
            AnnotationGeometry::Diameter {
                center_mm: c,
                radius_mm: er,
                leader_angle,
                ..
            }
            | AnnotationGeometry::Radius {
                center_mm: c,
                radius_mm: er,
                leader_angle,
                ..
            } => {
                let d = (c[0] - center_mm[0]).hypot(c[1] - center_mm[1]);
                let reach = radius_mm.abs().max(er.abs()).max(2.0) * 1.5;
                (d <= reach).then_some(leader_angle)
            }
            _ => None,
        })
        .collect();

    let view_box = DimensionBox2D::from_corners(lo, hi);
    let margin = 2.0 / scale;
    let r = radius_mm.abs().max(1.0);
    let mut best_inside: Option<f64> = None;
    let mut best_fallback = (f64::NEG_INFINITY, candidates[0]);

    for theta in candidates {
        let angle_clear = nearby_angles
            .iter()
            .all(|&used| angular_distance(theta, used) >= 0.55);
        let probe = DrawingAnnotation::new(AnnotationGeometry::Diameter {
            center_mm,
            radius_mm: r,
            leader_angle: theta,
            value_mm: 2.0 * r,
            label: format!("Ø{:.2}", 2.0 * r),
        });
        let Some(cand_box) = annotation_label_box(&probe, scale) else {
            continue;
        };
        let box_clear = !existing_boxes
            .iter()
            .any(|other| cand_box.intersects_with_margin(other, margin));
        let outside_view = !cand_box.intersects_with_margin(&view_box, 0.5 / scale);
        if angle_clear && box_clear && outside_view {
            return theta;
        }
        if angle_clear && box_clear && best_inside.is_none() {
            best_inside = Some(theta);
        }
        let min_clearance = existing_boxes
            .iter()
            .map(|other| cand_box.clearance_to(other))
            .fold(f64::INFINITY, f64::min);
        let min_ang = nearby_angles
            .iter()
            .map(|&used| angular_distance(theta, used))
            .fold(std::f64::consts::PI, f64::min);
        let exterior_bonus = if outside_view { 4.0 / scale } else { 0.0 };
        let score = (if min_clearance.is_finite() {
            min_clearance
        } else {
            100.0
        }) + min_ang * (5.0 / scale)
            + exterior_bonus;
        if score.total_cmp(&best_fallback.0).is_gt() {
            best_fallback = (score, theta);
        }
    }

    best_inside.unwrap_or(best_fallback.1)
}

/// Choose a deterministic lower-left sheet origin (`[x_mm, y_mm]`) for a newly inserted drawing
/// view so it stays strictly within sheet bounds and avoids both existing views and the
/// bottom-right ISO title block whenever space exists.
#[allow(clippy::too_many_arguments)]
pub fn select_non_overlapping_view_origin(
    sheet_size_mm: [f64; 2],
    view_size_mm: [f64; 2],
    existing_view_boxes: &[DimensionBox2D],
    margin_x: f64,
    margin_bottom: f64,
    margin_top: f64,
    gap_mm: f64,
) -> [f64; 2] {
    let sw = sheet_size_mm[0].max(1.0);
    let sh = sheet_size_mm[1].max(1.0);
    let vw = view_size_mm[0].max(1.0);
    let vh = view_size_mm[1].max(1.0);
    let min_x = margin_x.max(0.0);
    let min_y = margin_bottom.max(0.0);
    let max_x = (sw - margin_x - vw).max(min_x);
    let max_y = (sh - margin_top - vh).max(min_y);
    let gap = gap_mm.max(0.0);

    // Reserve the exact bottom-right ISO title block region drawn by the exchange sheet renderers.
    let tb_w = (sw * 0.42).clamp(60.0, 180.0);
    let tb_h = (sh * 0.14).clamp(20.0, 46.0);
    let title_block = DimensionBox2D::from_corners([sw - tb_w - 6.0, 0.0], [sw, tb_h + 6.0]);

    let mut xs: Vec<f64> = vec![min_x, max_x];
    let mut ys: Vec<f64> = vec![min_y, max_y, (tb_h + 10.0).clamp(min_y, max_y)];
    for bx in existing_view_boxes {
        xs.push((bx.max_mm[0] + gap).clamp(min_x, max_x));
        xs.push((bx.min_mm[0] - gap - vw).clamp(min_x, max_x));
        xs.push(bx.min_mm[0].clamp(min_x, max_x));
        ys.push((bx.max_mm[1] + gap).clamp(min_y, max_y));
        ys.push((bx.min_mm[1] - gap - vh).clamp(min_y, max_y));
        ys.push(bx.min_mm[1].clamp(min_y, max_y));
    }
    let grid_cols = 8usize;
    let grid_rows = 6usize;
    for col in 0..=grid_cols {
        let t = (col as f64) / (grid_cols as f64);
        xs.push(min_x + (max_x - min_x) * t);
    }
    for row in 0..=grid_rows {
        let t = (row as f64) / (grid_rows as f64);
        ys.push(min_y + (max_y - min_y) * t);
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() <= 0.5);
    ys.sort_by(f64::total_cmp);
    ys.dedup_by(|a, b| (*a - *b).abs() <= 0.5);

    // Search for a collision-free origin with progressive gap relaxation (`gap` -> `4mm` -> `0mm`).
    for required_margin in [gap * 0.5, 4.0_f64.min(gap), 0.0] {
        let mut best: Option<(f64, [f64; 2])> = None;
        for &y in ys.iter().rev() {
            for &x in &xs {
                let cand = DimensionBox2D::from_corners([x, y], [x + vw, y + vh]);
                if cand.intersects_with_margin(&title_block, 2.0) {
                    continue;
                }
                if existing_view_boxes
                    .iter()
                    .any(|other| cand.intersects_with_margin(other, required_margin))
                {
                    continue;
                }
                let min_clearance = existing_view_boxes
                    .iter()
                    .map(|other| cand.clearance_to(other))
                    .fold(f64::INFINITY, f64::min);
                // Prefer top-left to right reading order while rewarding healthy clearance.
                let score = (if min_clearance.is_finite() {
                    min_clearance.min(30.0)
                } else {
                    30.0
                }) * 4.0
                    + y * 0.08
                    - x * 0.03;
                if best.is_none_or(|(best_score, _)| score.total_cmp(&best_score).is_gt()) {
                    best = Some((score, [x, y]));
                }
            }
        }
        if let Some((_, origin)) = best {
            return origin;
        }
    }

    // Sheet is saturated: choose the bounded slot minimizing total overlap area.
    let mut best_overlap = (f64::INFINITY, [min_x, max_y]);
    for &y in ys.iter().rev() {
        for &x in &xs {
            let cand = DimensionBox2D::from_corners([x, y], [x + vw, y + vh]);
            let mut penalty = cand.overlap_area(&title_block) * 2.0;
            for other in existing_view_boxes {
                penalty += cand.overlap_area(other);
            }
            if penalty.total_cmp(&best_overlap.0).is_lt() {
                best_overlap = (penalty, [x, y]);
            }
        }
    }
    best_overlap.1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_linear_dimensions_step_outward_without_overlapping_labels() {
        let bounds = ([-40.0, -20.0], [40.0, 20.0]);
        let mut existing = Vec::new();
        for (idx, (length, start)) in [
            (80.0, [-40.0, 20.0]),
            (60.0, [-30.0, 20.0]),
            (40.0, [-20.0, 20.0]),
        ]
        .into_iter()
        .enumerate()
        {
            let end = [start[0] + length, 20.0];
            let offset = resolve_linear_dimension_offset(start, end, bounds, &existing, 1.0);
            let ann = DrawingAnnotation::new(AnnotationGeometry::Linear {
                start_mm: start,
                end_mm: end,
                offset_mm: offset,
                value_mm: length,
                label: format!("{length:.2}"),
            });
            let box_i = annotation_label_box(&ann, 1.0).expect("linear label box");
            for (prev_idx, prev) in existing.iter().enumerate() {
                let prev_box = annotation_label_box(prev, 1.0).expect("prev box");
                assert!(
                    !box_i.intersects_with_margin(&prev_box, 1.5),
                    "dimension {idx} ({box_i:?}) collided with dimension {prev_idx} ({prev_box:?})"
                );
            }
            assert!(
                offset[1] > 20.0,
                "top edge linear dimension must step outward above view silhouette: {offset:?}"
            );
            existing.push(ann);
        }
    }

    #[test]
    fn dense_diameter_callouts_and_balloons_choose_disjoint_leader_angles() {
        let bounds = ([-50.0, -30.0], [50.0, 30.0]);
        let mut existing = vec![DrawingAnnotation::new(AnnotationGeometry::BomBalloon {
            anchor_mm: [10.0, 10.0],
            center_mm: [24.0, 24.0],
            radius_mm: 4.5,
            item_number: 1,
            occurrence_id: "occ_1".to_owned(),
            definition_id: "def_1".to_owned(),
        })];
        let mut angles = Vec::new();
        for i in 0..4 {
            let center = [10.0 + (i as f64) * 1.5, 10.0];
            let angle = resolve_diameter_leader_angle(center, 6.0, bounds, &existing, 1.0);
            let ann = DrawingAnnotation::new(AnnotationGeometry::Diameter {
                center_mm: center,
                radius_mm: 6.0,
                leader_angle: angle,
                value_mm: 12.0,
                label: "Ø12.00".to_owned(),
            });
            let cand_box = annotation_label_box(&ann, 1.0).expect("diameter label box");
            for prev in &existing {
                let prev_box = annotation_label_box(prev, 1.0).expect("prev box");
                assert!(
                    !cand_box.intersects_with_margin(&prev_box, 1.5),
                    "diameter {i} at {angle:.2} rad collided with existing annotation: {cand_box:?} vs {prev_box:?}"
                );
            }
            angles.push(angle);
            existing.push(ann);
        }
        // Deterministic repeat yields identical angles.
        assert_eq!(
            resolve_diameter_leader_angle([10.0, 10.0], 6.0, bounds, &existing[..1], 1.0),
            angles[0]
        );
    }

    #[test]
    fn non_overlapping_view_origin_avoids_existing_views_and_title_block() {
        let a3 = [420.0, 297.0];
        let existing = vec![
            DimensionBox2D::from_corners([24.0, 50.0], [124.0, 130.0]),
            DimensionBox2D::from_corners([24.0, 155.0], [124.0, 235.0]),
            DimensionBox2D::from_corners([146.0, 50.0], [226.0, 130.0]),
            DimensionBox2D::from_corners([146.0, 155.0], [226.0, 235.0]),
        ];
        let origin =
            select_non_overlapping_view_origin(a3, [90.0, 75.0], &existing, 18.0, 36.0, 18.0, 22.0);
        let placed = DimensionBox2D::from_corners(origin, [origin[0] + 90.0, origin[1] + 75.0]);
        assert!(placed.min_mm[0] >= 18.0 && placed.max_mm[0] <= 402.0);
        assert!(placed.min_mm[1] >= 36.0 && placed.max_mm[1] <= 279.0);
        for prev in &existing {
            assert!(
                !placed.intersects_with_margin(prev, 4.0),
                "placed 5th view {placed:?} overlapped existing view {prev:?}"
            );
        }
        let title_block =
            DimensionBox2D::from_corners([420.0 - 176.4 - 6.0, 0.0], [420.0, 41.58 + 6.0]);
        assert!(
            !placed.intersects_with_margin(&title_block, 1.0),
            "placed 5th view {placed:?} overlapped A3 title block {title_block:?}"
        );
    }

    #[test]
    fn concentric_radial_callouts_stagger_quadrants_without_overlap() {
        let bounds = ([-32.0, -32.0], [32.0, 32.0]);
        let mut existing = Vec::new();
        let mut angles = Vec::new();
        for radius in [6.0, 21.0, 32.0] {
            let angle = resolve_diameter_leader_angle([0.0, 0.0], radius, bounds, &existing, 1.0);
            for &prev_angle in &angles {
                assert!(
                    angular_distance(angle, prev_angle) >= 0.50,
                    "concentric diameters must stagger by >= 0.50 rad: {angle:.2} vs {prev_angle:.2}"
                );
            }
            let ann = DrawingAnnotation::new(AnnotationGeometry::Diameter {
                center_mm: [0.0, 0.0],
                radius_mm: radius,
                leader_angle: angle,
                value_mm: 2.0 * radius,
                label: format!("Ø{:.2}", 2.0 * radius),
            });
            let cand_box = annotation_label_box(&ann, 1.0).expect("label box");
            for prev in &existing {
                let prev_box = annotation_label_box(prev, 1.0).expect("prev box");
                assert!(
                    !cand_box.intersects_with_margin(&prev_box, 1.5),
                    "concentric diameter boxes overlapped: {cand_box:?} vs {prev_box:?}"
                );
            }
            angles.push(angle);
            existing.push(ann);
        }
    }
}

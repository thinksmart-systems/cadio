//! Orthographic break-view shortening, break-line stroke generation, and coordinate remapping.
//!
//! Shortens long orthographic HLR projections across one or more non-overlapping break intervals
//! while keeping associative B-Rep dimensions locked to their true unshortened 3D values.

use std::f64::consts::TAU;

use cadio_model::drawing::{
    BreakInterval, BreakOrientation, BreakStyle, DrawingError, LinetypeSemantic,
    validate_break_intervals,
};

use super::{
    DrawingProjection, ProjectedCurve2D, ProjectedSegment, ProjectionView, ResolvedCurve,
    arc_sweep, compute_bounds, dist_2d, normalize_angle, sort_segments_canonically,
};

/// Piecewise monotone coordinate transform from unshortened view space to shortened view space
/// along one break axis.
#[derive(Clone, Debug, Default, PartialEq)]
struct AxisBreakMap {
    /// Sorted non-overlapping intervals `(start_mm, end_mm, gap_mm, cumulative_shift_after)`.
    intervals: Vec<(f64, f64, f64, f64)>,
}

impl AxisBreakMap {
    fn from_intervals(breaks: &[BreakInterval]) -> Self {
        let mut intervals = Vec::with_capacity(breaks.len());
        let mut cumulative = 0.0_f64;
        for br in breaks {
            cumulative += br.shortening_mm();
            intervals.push((br.start_mm, br.end_mm, br.gap_mm, cumulative));
        }
        Self { intervals }
    }

    fn map_coord(&self, u: f64) -> f64 {
        let mut prev_shift = 0.0_f64;
        for &(start, end, gap, shift_after) in &self.intervals {
            if u <= start {
                return u - prev_shift;
            }
            if u < end {
                let frac = (u - start) / (end - start);
                return (start - prev_shift) + frac * gap;
            }
            prev_shift = shift_after;
        }
        u - prev_shift
    }

    /// Retained slabs `(low, high, shift)` in unshortened coordinates.
    fn slabs(&self) -> Vec<(f64, f64, f64)> {
        let mut slabs = Vec::with_capacity(self.intervals.len() + 1);
        let mut low = f64::NEG_INFINITY;
        let mut shift = 0.0_f64;
        for &(start, end, _, shift_after) in &self.intervals {
            slabs.push((low, start, shift));
            low = end;
            shift = shift_after;
        }
        slabs.push((low, f64::INFINITY, shift));
        slabs
    }

    fn shift_for_value(&self, u: f64, tol: f64) -> Option<f64> {
        let mut prev_shift = 0.0_f64;
        for &(start, end, _, shift_after) in &self.intervals {
            if u <= start + tol {
                return Some(prev_shift);
            }
            if u < end - tol {
                return None;
            }
            prev_shift = shift_after;
        }
        Some(prev_shift)
    }

    fn boundary_values(&self) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.intervals.len() * 2);
        for &(start, end, _, _) in &self.intervals {
            out.push(start);
            out.push(end);
        }
        out
    }
}

/// Piecewise 2D coordinate transform produced by [`apply_break_view`].
///
/// Remapping associative annotation anchor coordinates through [`Self::map_point`] keeps witness
/// lines aligned with shortened paper geometry while leaving true measured B-Rep dimension values
/// intact.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BreakCoordinateMap {
    horizontal: AxisBreakMap,
    vertical: AxisBreakMap,
}

impl BreakCoordinateMap {
    /// Map one 2D point from unshortened orthographic view space into shortened view space.
    pub fn map_point(&self, point: [f64; 2]) -> [f64; 2] {
        [
            self.horizontal.map_coord(point[0]),
            self.vertical.map_coord(point[1]),
        ]
    }
}

/// Output of applying orthographic break intervals to a [`DrawingProjection`].
#[derive(Clone, Debug, PartialEq)]
pub struct BrokenProjection {
    /// Shortened projection containing clipped, shifted segments and exact shortened bounds.
    pub projection: DrawingProjection,
    /// Generated `Zigzag` or `SCurve` break-line strokes, each tagged `LinetypeSemantic::Callout`.
    pub break_curves: Vec<ResolvedCurve>,
    /// Coordinate transform for remapping associative annotations after 3D B-Rep measurement.
    pub mapper: BreakCoordinateMap,
}

/// Whether `view` is one of the six principal orthographic projections eligible for break views.
pub fn is_orthographic_view(view: ProjectionView) -> bool {
    matches!(
        view,
        ProjectionView::Front
            | ProjectionView::Back
            | ProjectionView::Top
            | ProjectionView::Bottom
            | ProjectionView::Left
            | ProjectionView::Right
    )
}

/// Apply orthographic break intervals to `projection`, returning shortened geometry, callout break
/// strokes, and the piecewise coordinate mapper for associative annotations.
pub fn apply_break_view(
    view_name: &str,
    projection: &DrawingProjection,
    breaks: &[BreakInterval],
) -> Result<BrokenProjection, DrawingError> {
    if breaks.is_empty() {
        return Ok(BrokenProjection {
            projection: projection.clone(),
            break_curves: Vec::new(),
            mapper: BreakCoordinateMap::default(),
        });
    }
    if !is_orthographic_view(projection.view) {
        return Err(DrawingError::InvalidBreak {
            view: view_name.to_owned(),
            reason: "break views are only supported on orthographic views".to_owned(),
        });
    }
    validate_break_intervals(view_name, breaks)?;
    if projection.is_empty() {
        return Err(DrawingError::InvalidBreak {
            view: view_name.to_owned(),
            reason: "cannot apply a break to an empty projection".to_owned(),
        });
    }

    let horizontal: Vec<BreakInterval> = breaks
        .iter()
        .copied()
        .filter(|br| br.orientation == BreakOrientation::Horizontal)
        .collect();
    let vertical: Vec<BreakInterval> = breaks
        .iter()
        .copied()
        .filter(|br| br.orientation == BreakOrientation::Vertical)
        .collect();

    let size = projection.bounds_size();
    let tol = (size[0].max(size[1]) * 1e-7).clamp(1e-7, 1e-4);

    let mut segments = projection.segments.clone();
    let mut break_curves: Vec<ResolvedCurve> = Vec::new();
    let mut h_map = AxisBreakMap::default();
    let mut v_map = AxisBreakMap::default();

    if !horizontal.is_empty() {
        h_map = AxisBreakMap::from_intervals(&horizontal);
        let (next_segments, next_breaks) =
            apply_axis_breaks(view_name, &segments, &break_curves, &horizontal, 0, tol)?;
        segments = next_segments;
        break_curves = next_breaks;
    }

    if !vertical.is_empty() {
        v_map = AxisBreakMap::from_intervals(&vertical);
        let (next_segments, next_breaks) =
            apply_axis_breaks(view_name, &segments, &break_curves, &vertical, 1, tol)?;
        segments = next_segments;
        break_curves = next_breaks;
    }

    sort_segments_canonically(&mut segments);
    let (bounds_min, bounds_max) = compute_bounds(&segments);

    Ok(BrokenProjection {
        projection: DrawingProjection {
            view: projection.view,
            bounds_min,
            bounds_max,
            segments,
        },
        break_curves,
        mapper: BreakCoordinateMap {
            horizontal: h_map,
            vertical: v_map,
        },
    })
}

fn apply_axis_breaks(
    view_name: &str,
    segments: &[ProjectedSegment],
    existing_breaks: &[ResolvedCurve],
    intervals: &[BreakInterval],
    axis: usize,
    tol: f64,
) -> Result<(Vec<ProjectedSegment>, Vec<ResolvedCurve>), DrawingError> {
    let cross = 1 - axis;
    let (orig_min, orig_max) = compute_bounds(segments);
    let view_lo = orig_min[axis];
    let view_hi = orig_max[axis];
    let axis_name = if axis == 0 { "horizontal" } else { "vertical" };

    // Every break interval must leave surviving geometry strictly on both sides.
    for br in intervals {
        if br.start_mm <= view_lo + tol && br.end_mm >= view_hi - tol {
            return Err(DrawingError::InvalidBreak {
                view: view_name.to_owned(),
                reason: format!(
                    "{axis_name} break [{}, {}] removes the entire view span [{view_lo:.3}, {view_hi:.3}]",
                    br.start_mm, br.end_mm
                ),
            });
        }
        if br.start_mm <= view_lo + tol {
            return Err(DrawingError::InvalidBreak {
                view: view_name.to_owned(),
                reason: format!(
                    "{axis_name} break start_mm ({}) leaves no surviving geometry below the break (view min {view_lo:.3})",
                    br.start_mm
                ),
            });
        }
        if br.end_mm >= view_hi - tol {
            return Err(DrawingError::InvalidBreak {
                view: view_name.to_owned(),
                reason: format!(
                    "{axis_name} break end_mm ({}) leaves no surviving geometry above the break (view max {view_hi:.3})",
                    br.end_mm
                ),
            });
        }
    }

    let axis_map = AxisBreakMap::from_intervals(intervals);
    let slabs = axis_map.slabs();

    let mut clipped_segments = Vec::with_capacity(segments.len());
    for seg in segments {
        for curve in clip_curve_along_axis(seg.curve, &axis_map, &slabs, axis, tol) {
            clipped_segments.push(ProjectedSegment {
                curve,
                kind: seg.kind,
                source_body: seg.source_body.clone(),
                source_edge: seg.source_edge.clone(),
            });
        }
    }

    // Verify that surviving segments actually remain on both sides of each collapsed gap.
    if clipped_segments.is_empty() {
        return Err(DrawingError::InvalidBreak {
            view: view_name.to_owned(),
            reason: format!("{axis_name} break removed all projected geometry"),
        });
    }
    let (new_min, new_max) = compute_bounds(&clipped_segments);
    let fallback_cross = (new_min[cross], new_max[cross]);

    let mut next_breaks = Vec::with_capacity(existing_breaks.len() + intervals.len() * 16);
    for existing in existing_breaks {
        for curve in clip_curve_along_axis(existing.curve, &axis_map, &slabs, axis, tol) {
            next_breaks.push(ResolvedCurve {
                curve,
                linetype: existing.linetype,
            });
        }
    }

    let mut prev_shift = 0.0_f64;
    for br in intervals {
        let u_left = br.start_mm - prev_shift;
        let u_right = u_left + br.gap_mm;
        let has_left = clipped_segments
            .iter()
            .any(|seg| curve_axis_bounds(seg.curve, axis).0 < u_left - tol);
        let has_right = clipped_segments
            .iter()
            .any(|seg| curve_axis_bounds(seg.curve, axis).1 > u_right + tol);
        if !has_left || !has_right {
            return Err(DrawingError::InvalidBreak {
                view: view_name.to_owned(),
                reason: format!(
                    "{axis_name} break [{}, {}] does not leave surviving geometry on both sides",
                    br.start_mm, br.end_mm
                ),
            });
        }

        let left_cross = local_cross_bounds(&clipped_segments, axis, u_left, tol * 16.0)
            .unwrap_or(fallback_cross);
        let right_cross = local_cross_bounds(&clipped_segments, axis, u_right, tol * 16.0)
            .unwrap_or(fallback_cross);

        emit_break_stroke(
            br.style,
            axis,
            u_left,
            left_cross,
            br.gap_mm,
            true,
            &mut next_breaks,
        );
        emit_break_stroke(
            br.style,
            axis,
            u_right,
            right_cross,
            br.gap_mm,
            false,
            &mut next_breaks,
        );
        prev_shift += br.shortening_mm();
    }

    Ok((clipped_segments, next_breaks))
}

fn shift_point_along(mut p: [f64; 2], axis: usize, shift: f64) -> [f64; 2] {
    p[axis] -= shift;
    p
}

fn shift_curve_along(curve: ProjectedCurve2D, axis: usize, shift: f64) -> ProjectedCurve2D {
    match curve {
        ProjectedCurve2D::Line { start, end } => ProjectedCurve2D::Line {
            start: shift_point_along(start, axis, shift),
            end: shift_point_along(end, axis, shift),
        },
        ProjectedCurve2D::Circle { center, radius } => ProjectedCurve2D::Circle {
            center: shift_point_along(center, axis, shift),
            radius,
        },
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => ProjectedCurve2D::Arc {
            center: shift_point_along(center, axis, shift),
            radius,
            start_angle,
            end_angle,
            ccw,
        },
    }
}

fn clip_curve_along_axis(
    curve: ProjectedCurve2D,
    axis_map: &AxisBreakMap,
    slabs: &[(f64, f64, f64)],
    axis: usize,
    tol: f64,
) -> Vec<ProjectedCurve2D> {
    match curve {
        ProjectedCurve2D::Line { start, end } => clip_line_to_slabs(start, end, slabs, axis, tol),
        ProjectedCurve2D::Circle { center, radius } => {
            let lo = center[axis] - radius;
            let hi = center[axis] + radius;
            for &(slab_lo, slab_hi, shift) in slabs {
                if lo >= slab_lo - tol && hi <= slab_hi + tol {
                    return vec![shift_curve_along(curve, axis, shift)];
                }
            }
            clip_circle_to_slabs(center, radius, axis_map, axis, tol)
        }
        ProjectedCurve2D::Arc {
            center,
            radius,
            start_angle,
            end_angle,
            ccw,
        } => {
            let (lo, hi) = curve_axis_bounds(curve, axis);
            for &(slab_lo, slab_hi, shift) in slabs {
                if lo >= slab_lo - tol && hi <= slab_hi + tol {
                    return vec![shift_curve_along(curve, axis, shift)];
                }
            }
            clip_arc_to_slabs(
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
                axis_map,
                axis,
                tol,
            )
        }
    }
}

fn clip_line_to_slabs(
    start: [f64; 2],
    end: [f64; 2],
    slabs: &[(f64, f64, f64)],
    axis: usize,
    tol: f64,
) -> Vec<ProjectedCurve2D> {
    let mut out = Vec::new();
    let d_axis = end[axis] - start[axis];
    for &(slab_lo, slab_hi, shift) in slabs {
        let (t0, t1) = if d_axis.abs() <= tol {
            let u = 0.5 * (start[axis] + end[axis]);
            if u < slab_lo - tol || u > slab_hi + tol {
                continue;
            }
            (0.0, 1.0)
        } else {
            let mut near = if slab_lo.is_finite() {
                (slab_lo - start[axis]) / d_axis
            } else if d_axis > 0.0 {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            };
            let mut far = if slab_hi.is_finite() {
                (slab_hi - start[axis]) / d_axis
            } else if d_axis > 0.0 {
                f64::INFINITY
            } else {
                f64::NEG_INFINITY
            };
            if near > far {
                std::mem::swap(&mut near, &mut far);
            }
            let t0 = near.max(0.0);
            let t1 = far.min(1.0);
            if t0 >= t1 {
                continue;
            }
            (t0, t1)
        };
        let p0 = [
            start[0] + (end[0] - start[0]) * t0,
            start[1] + (end[1] - start[1]) * t0,
        ];
        let p1 = [
            start[0] + (end[0] - start[0]) * t1,
            start[1] + (end[1] - start[1]) * t1,
        ];
        if dist_2d(p0, p1) > tol {
            out.push(ProjectedCurve2D::Line {
                start: shift_point_along(p0, axis, shift),
                end: shift_point_along(p1, axis, shift),
            });
        }
    }
    out
}

fn circle_boundary_angles(
    center: [f64; 2],
    radius: f64,
    boundaries: &[f64],
    axis: usize,
    tol: f64,
) -> Vec<f64> {
    let mut angles = Vec::new();
    if radius <= tol {
        return angles;
    }
    for &u_cut in boundaries {
        let ratio = (u_cut - center[axis]) / radius;
        if ratio.abs() >= 1.0 - 1e-12 {
            continue;
        }
        if axis == 0 {
            let theta = ratio.acos();
            angles.push(normalize_angle(theta));
            angles.push(normalize_angle(-theta));
        } else {
            let theta = ratio.asin();
            angles.push(normalize_angle(theta));
            angles.push(normalize_angle(std::f64::consts::PI - theta));
        }
    }
    angles.sort_by(f64::total_cmp);
    angles.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);
    angles
}

fn clip_circle_to_slabs(
    center: [f64; 2],
    radius: f64,
    axis_map: &AxisBreakMap,
    axis: usize,
    tol: f64,
) -> Vec<ProjectedCurve2D> {
    let boundaries = axis_map.boundary_values();
    let angles = circle_boundary_angles(center, radius, &boundaries, axis, tol);
    if angles.len() < 2 {
        let u_mid = center[axis];
        return axis_map
            .shift_for_value(u_mid, tol)
            .map(|shift| {
                vec![ProjectedCurve2D::Circle {
                    center: shift_point_along(center, axis, shift),
                    radius,
                }]
            })
            .unwrap_or_default();
    }

    let mut out = Vec::new();
    for i in 0..angles.len() {
        let a0 = angles[i];
        let a1 = angles[(i + 1) % angles.len()];
        let sweep = arc_sweep(a0, a1, true);
        if sweep * radius <= tol {
            continue;
        }
        let mid_angle = a0 + 0.5 * sweep;
        let u_mid = center[axis]
            + radius
                * if axis == 0 {
                    mid_angle.cos()
                } else {
                    mid_angle.sin()
                };
        if let Some(shift) = axis_map.shift_for_value(u_mid, tol) {
            out.push(ProjectedCurve2D::Arc {
                center: shift_point_along(center, axis, shift),
                radius,
                start_angle: a0,
                end_angle: a1,
                ccw: true,
            });
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn clip_arc_to_slabs(
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    end_angle: f64,
    ccw: bool,
    axis_map: &AxisBreakMap,
    axis: usize,
    tol: f64,
) -> Vec<ProjectedCurve2D> {
    let sweep = arc_sweep(start_angle, end_angle, ccw);
    if sweep <= 1e-12 || radius <= tol {
        return Vec::new();
    }
    let dir = if ccw { 1.0 } else { -1.0 };
    let boundaries = axis_map.boundary_values();
    let cand_angles = circle_boundary_angles(center, radius, &boundaries, axis, tol);
    let mut fracs = vec![0.0_f64, 1.0_f64];
    for theta in cand_angles {
        let delta = (dir * (theta - start_angle)).rem_euclid(TAU);
        if delta > 1e-9 && delta < sweep - 1e-9 {
            fracs.push(delta / sweep);
        }
    }
    fracs.sort_by(f64::total_cmp);
    fracs.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut out = Vec::new();
    for pair in fracs.windows(2) {
        let f0 = pair[0];
        let f1 = pair[1];
        if (f1 - f0) * sweep * radius <= tol {
            continue;
        }
        let a0 = normalize_angle(start_angle + dir * sweep * f0);
        let a1 = normalize_angle(start_angle + dir * sweep * f1);
        let mid_angle = start_angle + dir * sweep * 0.5 * (f0 + f1);
        let u_mid = center[axis]
            + radius
                * if axis == 0 {
                    mid_angle.cos()
                } else {
                    mid_angle.sin()
                };
        if let Some(shift) = axis_map.shift_for_value(u_mid, tol) {
            out.push(ProjectedCurve2D::Arc {
                center: shift_point_along(center, axis, shift),
                radius,
                start_angle: a0,
                end_angle: a1,
                ccw,
            });
        }
    }
    out
}

fn curve_axis_bounds(curve: ProjectedCurve2D, axis: usize) -> (f64, f64) {
    let (lo, hi) = super::sheet::curve_bounds_2d(curve);
    (lo[axis], hi[axis])
}

/// Measure the local cross-axis silhouette extent `(v_min, v_max)` where clipped segments meet
/// a break boundary at `u_cut`.
fn local_cross_bounds(
    segments: &[ProjectedSegment],
    axis: usize,
    u_cut: f64,
    tol: f64,
) -> Option<(f64, f64)> {
    let cross = 1 - axis;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut hit = |p: [f64; 2]| {
        if (p[axis] - u_cut).abs() <= tol {
            v_min = v_min.min(p[cross]);
            v_max = v_max.max(p[cross]);
        }
    };
    for seg in segments {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                hit(start);
                hit(end);
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ..
            } => {
                hit([
                    center[0] + radius * start_angle.cos(),
                    center[1] + radius * start_angle.sin(),
                ]);
                hit([
                    center[0] + radius * end_angle.cos(),
                    center[1] + radius * end_angle.sin(),
                ]);
            }
            ProjectedCurve2D::Circle { center, radius } => {
                if (center[axis] - u_cut).abs() <= radius + tol {
                    let dy = (radius * radius - (center[axis] - u_cut).powi(2))
                        .max(0.0)
                        .sqrt();
                    let lo_pt = if axis == 0 {
                        [u_cut, center[cross] - dy]
                    } else {
                        [center[cross] - dy, u_cut]
                    };
                    let hi_pt = if axis == 0 {
                        [u_cut, center[cross] + dy]
                    } else {
                        [center[cross] + dy, u_cut]
                    };
                    hit(lo_pt);
                    hit(hi_pt);
                }
            }
        }
    }
    if v_min.is_finite() && v_max.is_finite() && v_max > v_min + 1e-9 {
        Some((v_min, v_max))
    } else {
        None
    }
}

fn emit_break_stroke(
    style: BreakStyle,
    axis: usize,
    u_cut: f64,
    cross_bounds: (f64, f64),
    gap_mm: f64,
    is_low_side: bool,
    out: &mut Vec<ResolvedCurve>,
) {
    let (v_min, v_max) = cross_bounds;
    let span = (v_max - v_min).max(1.0);
    let mid_v = 0.5 * (v_min + v_max);
    let amp = (gap_mm * 0.25)
        .min(span * 0.18)
        .max(0.25)
        .min(gap_mm * 0.35);

    let pt = |u: f64, v: f64| -> [f64; 2] { if axis == 0 { [u, v] } else { [v, u] } };

    let push_polyline = |pts: &[[f64; 2]], dst: &mut Vec<ResolvedCurve>| {
        for pair in pts.windows(2) {
            if dist_2d(pair[0], pair[1]) > 1e-9 {
                dst.push(ResolvedCurve {
                    curve: ProjectedCurve2D::Line {
                        start: pair[0],
                        end: pair[1],
                    },
                    linetype: LinetypeSemantic::Callout,
                });
            }
        }
    };

    match style {
        BreakStyle::Zigzag => {
            // ISO 128 long-break polyline: passes cleanly through both silhouette endpoints
            // `(u_cut, v_min)` and `(u_cut, v_max)` with a crisp central triangular jog.
            let ext = (span * 0.12).clamp(1.0, 3.0);
            let jog_v = (span * 0.18).clamp(0.6, 4.0).min(span * 0.4);
            let pts = [
                pt(u_cut, v_min - ext),
                pt(u_cut, v_min),
                pt(u_cut, mid_v - jog_v),
                pt(u_cut - amp, mid_v - jog_v * 0.35),
                pt(u_cut + amp, mid_v + jog_v * 0.35),
                pt(u_cut, mid_v + jog_v),
                pt(u_cut, v_max),
                pt(u_cut, v_max + ext),
            ];
            push_polyline(&pts, out);
        }
        BreakStyle::SCurve => {
            // Tubular / shaft S-curve break strokes spanning `(u_cut, v_min)..=(u_cut, v_max)`,
            // plus a mirrored gap-facing return loop on one half.
            const STEPS: usize = 16;
            let side_sign = if is_low_side { 1.0 } else { -1.0 };
            let primary: Vec<[f64; 2]> = (0..=STEPS)
                .map(|i| {
                    let s = i as f64 / STEPS as f64;
                    let v = v_min + s * span;
                    let u = u_cut + side_sign * amp * (TAU * s).sin();
                    pt(u, v)
                })
                .collect();
            push_polyline(&primary, out);

            const LOOP_STEPS: usize = 8;
            let (t_start, t_end) = if is_low_side { (0.5, 1.0) } else { (0.0, 0.5) };
            let return_loop: Vec<[f64; 2]> = (0..=LOOP_STEPS)
                .map(|i| {
                    let frac = i as f64 / LOOP_STEPS as f64;
                    let t = t_start + (t_end - t_start) * frac;
                    let v = v_min + t * span;
                    let u = u_cut - side_sign * amp * (TAU * t).sin();
                    pt(u, v)
                })
                .collect();
            push_polyline(&return_loop, out);
        }
    }
}

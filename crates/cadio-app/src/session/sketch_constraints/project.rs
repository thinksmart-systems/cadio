//! Geometric constraint projection, residual evaluation, and arc Jacobian helpers.

use super::*;

/// Similarity-preserving local chord coordinates for an arc's `through` point,
/// so moving either endpoint keeps the arc's bulge and non-collinearity intact.
#[derive(Clone, Copy)]
pub(super) struct ArcChordFrame {
    pub(super) arc_pos: usize,
    pub(super) seg_idx: usize,
    pub(super) from_idx: usize,
    pub(super) to_idx: usize,
    pub(super) t_coeff: f64,
    pub(super) n_coeff: f64,
    pub(super) degenerate: bool,
    pub(super) old_from: Point2,
    pub(super) old_to: Point2,
}

pub(super) fn snapshot_arc_frames(
    points: &[Point2],
    arcs: &[(usize, Point2)],
) -> Vec<ArcChordFrame> {
    let mut frames = Vec::with_capacity(arcs.len());
    for (arc_pos, &(seg_idx, through)) in arcs.iter().enumerate() {
        let Some((from_idx, to_idx)) = segment_vertex_indices(seg_idx, points, arcs) else {
            continue;
        };
        let from = points[from_idx];
        let to = points[to_idx];
        let chord = sub(to, from);
        let half_len = 0.5 * norm(chord);
        if let Some(u) = normalized(chord)
            && half_len > 1e-12
        {
            let mid = from.midpoint(to);
            let rel = sub(through, mid);
            let n = left_normal(u);
            frames.push(ArcChordFrame {
                arc_pos,
                seg_idx,
                from_idx,
                to_idx,
                t_coeff: dot(rel, u) / half_len,
                n_coeff: dot(rel, n) / half_len,
                degenerate: false,
                old_from: from,
                old_to: to,
            });
        } else {
            frames.push(ArcChordFrame {
                arc_pos,
                seg_idx,
                from_idx,
                to_idx,
                t_coeff: 0.0,
                n_coeff: 0.0,
                degenerate: true,
                old_from: from,
                old_to: to,
            });
        }
    }
    frames
}

pub(super) fn refresh_other_arcs(
    points: &[Point2],
    arcs: &mut [(usize, Point2)],
    frames: &[ArcChordFrame],
    skip_seg_a: Option<usize>,
    skip_seg_b: Option<usize>,
) {
    for frame in frames {
        if Some(frame.seg_idx) == skip_seg_a || Some(frame.seg_idx) == skip_seg_b {
            continue;
        }
        let from = points[frame.from_idx];
        let to = points[frame.to_idx];
        if from == frame.old_from && to == frame.old_to {
            continue;
        }
        if frame.degenerate {
            let avg_dp = scale(add(sub(from, frame.old_from), sub(to, frame.old_to)), 0.5);
            arcs[frame.arc_pos].1 = add(arcs[frame.arc_pos].1, avg_dp);
            continue;
        }
        let chord = sub(to, from);
        let half_len = 0.5 * norm(chord);
        if let Some(u) = normalized(chord)
            && half_len > 1e-12
        {
            let mid = from.midpoint(to);
            let n = left_normal(u);
            let rel = scale(
                add(scale(u, frame.t_coeff), scale(n, frame.n_coeff)),
                half_len,
            );
            arcs[frame.arc_pos].1 = add(mid, rel);
        }
    }
}

fn project_axis_alignment(
    i: usize,
    j: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
    horizontal: bool,
) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 {
        return;
    }
    let frames = snapshot_arc_frames(points, arcs);
    if horizontal {
        let dy = points[j].y - points[i].y;
        points[i].y += dy * (wi / w_sum);
        points[j].y -= dy * (wj / w_sum);
    } else {
        let dx = points[j].x - points[i].x;
        points[i].x += dx * (wi / w_sum);
        points[j].x -= dx * (wj / w_sum);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn project_distance_pair(i: usize, j: usize, target: f64, points: &mut [Point2], weights: &[f64]) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 {
        return;
    }
    let delta = sub(points[j], points[i]);
    let dist = norm(delta);
    let dir = if dist > 1e-12 {
        scale(delta, 1.0 / dist)
    } else {
        Point2::new(1.0, 0.0)
    };
    let err = dist - target;
    points[i] = add(points[i], scale(dir, err * (wi / w_sum)));
    points[j] = sub(points[j], scale(dir, err * (wj / w_sum)));
}

fn project_equal_lines(
    a: usize,
    b: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    let w_total = wa + wb;
    if w_total <= 0.0 {
        return;
    }
    let len_a = points[a0].distance(points[a1]);
    let len_b = points[b0].distance(points[b1]);
    let target = (wb * len_a + wa * len_b) / w_total;
    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 {
        project_distance_pair(a0, a1, target, points, weights);
    }
    if wb > 0.0 {
        project_distance_pair(b0, b1, target, points, weights);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn rotate_segment_about_centroid(
    i: usize,
    j: usize,
    target_dir: Point2,
    len: f64,
    points: &mut [Point2],
    weights: &[f64],
) {
    let wi = weights[i];
    let wj = weights[j];
    let w_sum = wi + wj;
    if w_sum <= 0.0 || !len.is_finite() || len <= 1e-12 {
        return;
    }
    let pivot = add(scale(points[i], wj / w_sum), scale(points[j], wi / w_sum));
    points[i] = sub(pivot, scale(target_dir, len * (wi / w_sum)));
    points[j] = add(pivot, scale(target_dir, len * (wj / w_sum)));
}

fn project_parallel_or_perpendicular(
    a: usize,
    b: usize,
    perpendicular: bool,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
        return;
    }
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let da = sub(points[a1], points[a0]);
    let db = sub(points[b1], points[b0]);
    let la = norm(da);
    let lb = norm(db);
    let (Some(ua), Some(ub)) = (normalized(da), normalized(db)) else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    if wa + wb <= 0.0 {
        return;
    }

    let (u_target_a, u_target_b) = if perpendicular {
        let left = left_normal(ub);
        let right = right_normal(ub);
        let ub_perp = if dot(ua, left) >= 0.0 { left } else { right };
        let Some(u_a) = normalized(add(scale(ua, wb), scale(ub_perp, wa))) else {
            return;
        };
        let n1 = left_normal(u_a);
        let n2 = right_normal(u_a);
        let u_b = if dot(ub, n1) >= 0.0 { n1 } else { n2 };
        (u_a, u_b)
    } else {
        let same_sign = dot(ua, ub) >= 0.0;
        let ub_signed = if same_sign { ub } else { scale(ub, -1.0) };
        let Some(u_a) = normalized(add(scale(ua, wb), scale(ub_signed, wa))) else {
            return;
        };
        let u_b = if same_sign { u_a } else { scale(u_a, -1.0) };
        (u_a, u_b)
    };

    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 {
        rotate_segment_about_centroid(a0, a1, u_target_a, la, points, weights);
    }
    if wb > 0.0 {
        rotate_segment_about_centroid(b0, b1, u_target_b, lb, points, weights);
    }
    refresh_other_arcs(points, arcs, &frames, None, None);
}

fn project_tangent(
    line: usize,
    arc: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
        return;
    }
    let (Some((l0_idx, l1_idx)), Some((a0_idx, a1_idx))) = (
        segment_vertex_indices(line, points, arcs),
        segment_vertex_indices(arc, points, arcs),
    ) else {
        return;
    };
    let Some(f) = point_to_line_signed_clearance(arc, line, points, arcs) else {
        return;
    };
    if f.abs() <= EARLY_STOP_TOL {
        return;
    }
    let mut verts = Vec::with_capacity(4);
    for v in [l0_idx, l1_idx, a0_idx, a1_idx] {
        if !verts.contains(&v) {
            verts.push(v);
        }
    }
    let grad_rows = central_diff_arc_rows(
        points,
        &verts,
        |pts| Some(vec![point_to_line_signed_clearance(arc, line, pts, arcs)?]),
        1,
    );
    let grad = &grad_rows[0];
    let mut denom = 0.0;
    for &v in &verts {
        let gx = grad[2 * v];
        let gy = grad[2 * v + 1];
        if !gx.is_finite() || !gy.is_finite() {
            return;
        }
        denom += weights[v] * (gx * gx + gy * gy);
    }
    if !denom.is_finite() || denom <= 1e-18 {
        return;
    }

    let frames = snapshot_arc_frames(points, arcs);
    let base_points = points.to_vec();
    let mut alpha = 1.0;
    let mut accepted = false;
    for _ in 0..8 {
        let mut candidate = base_points.clone();
        let mut ok = true;
        for &v in &verts {
            let step = alpha * weights[v] * (f / denom);
            candidate[v].x -= step * grad[2 * v];
            candidate[v].y -= step * grad[2 * v + 1];
            if !point_is_finite(candidate[v]) {
                ok = false;
                break;
            }
        }
        if ok
            && candidate[l0_idx].distance(candidate[l1_idx]) > 1e-12
            && arc_circle(arc, &candidate, arcs).is_some()
        {
            points.copy_from_slice(&candidate);
            accepted = true;
            break;
        }
        alpha *= 0.5;
    }
    if accepted {
        refresh_other_arcs(points, arcs, &frames, Some(arc), None);
    }
}

fn scale_single_arc_to_radius(
    seg_idx: usize,
    target_radius: f64,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((i, j)) = segment_vertex_indices(seg_idx, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == seg_idx) else {
        return;
    };
    let Some((centre, radius)) = arc_circle(seg_idx, points, arcs) else {
        return;
    };
    if radius <= 1e-12 || !target_radius.is_finite() || target_radius <= 0.0 {
        return;
    }
    let factor = target_radius / radius;
    let wi = weights[i];
    let wj = weights[j];
    let through = arcs[arc_pos].1;

    if wi > 0.0 && wj > 0.0 {
        points[i] = add(centre, scale(sub(points[i], centre), factor));
        points[j] = add(centre, scale(sub(points[j], centre), factor));
        arcs[arc_pos].1 = add(centre, scale(sub(through, centre), factor));
    } else if wi == 0.0 && wj > 0.0 {
        let new_centre = add(points[i], scale(sub(centre, points[i]), factor));
        points[j] = add(new_centre, scale(sub(points[j], centre), factor));
        arcs[arc_pos].1 = add(new_centre, scale(sub(through, centre), factor));
    } else if wj == 0.0 && wi > 0.0 {
        let new_centre = add(points[j], scale(sub(centre, points[j]), factor));
        points[i] = add(new_centre, scale(sub(points[i], centre), factor));
        arcs[arc_pos].1 = add(new_centre, scale(sub(through, centre), factor));
    } else {
        // Both endpoints are anchored: adjust `through` along the perpendicular bisector if feasible.
        let chord_len = points[i].distance(points[j]);
        if 2.0 * target_radius >= chord_len {
            let half = 0.5 * chord_len;
            let dist_to_mid = (target_radius * target_radius - half * half)
                .max(0.0)
                .sqrt();
            let mid = points[i].midpoint(points[j]);
            if let Some(u) = normalized(sub(points[j], points[i])) {
                let n = left_normal(u);
                let side = if dot(sub(through, mid), n) >= 0.0 {
                    1.0
                } else {
                    -1.0
                };
                let new_centre = add(mid, scale(n, -side * dist_to_mid));
                let radial_mid = scale(n, side * target_radius);
                arcs[arc_pos].1 = add(new_centre, radial_mid);
            }
        }
    }
}

fn project_equal_arcs(
    a: usize,
    b: usize,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let (Some((a0, a1)), Some((b0, b1))) = (
        segment_vertex_indices(a, points, arcs),
        segment_vertex_indices(b, points, arcs),
    ) else {
        return;
    };
    let (Some((_, ra)), Some((_, rb))) = (arc_circle(a, points, arcs), arc_circle(b, points, arcs))
    else {
        return;
    };
    let wa = weights[a0] + weights[a1];
    let wb = weights[b0] + weights[b1];
    let w_total = wa + wb;
    if w_total <= 0.0 {
        return;
    }
    let target_radius = (wb * ra + wa * rb) / w_total;
    let frames = snapshot_arc_frames(points, arcs);
    if wa > 0.0 || arcs.iter().any(|(after, _)| *after == a) {
        scale_single_arc_to_radius(a, target_radius, points, arcs, weights);
    }
    if wb > 0.0 || arcs.iter().any(|(after, _)| *after == b) {
        scale_single_arc_to_radius(b, target_radius, points, arcs, weights);
    }
    refresh_other_arcs(points, arcs, &frames, Some(a), Some(b));
}

fn translate_arc_center(
    seg_idx: usize,
    target_centre: Point2,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((i, j)) = segment_vertex_indices(seg_idx, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == seg_idx) else {
        return;
    };
    let Some((centre, radius)) = arc_circle(seg_idx, points, arcs) else {
        return;
    };
    let delta = sub(target_centre, centre);
    let wi = weights[i];
    let wj = weights[j];
    if wi > 0.0 && wj > 0.0 {
        points[i] = add(points[i], delta);
        points[j] = add(points[j], delta);
        arcs[arc_pos].1 = add(arcs[arc_pos].1, delta);
    } else if wi == 0.0 && wj > 0.0 {
        // Keep anchored `i` fixed; move `j` and `through` onto the circle centered at `target_centre`.
        let r = points[i].distance(target_centre);
        if r > 1e-12 {
            let scale_r = r / radius.max(1e-12);
            points[j] = add(target_centre, scale(sub(points[j], centre), scale_r));
            arcs[arc_pos].1 = add(target_centre, scale(sub(arcs[arc_pos].1, centre), scale_r));
        }
    } else if wj == 0.0 && wi > 0.0 {
        let r = points[j].distance(target_centre);
        if r > 1e-12 {
            let scale_r = r / radius.max(1e-12);
            points[i] = add(target_centre, scale(sub(points[i], centre), scale_r));
            arcs[arc_pos].1 = add(target_centre, scale(sub(arcs[arc_pos].1, centre), scale_r));
        }
    }
}

fn project_concentric(
    a: usize,
    target: ArcTarget,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    let Some((a0, a1)) = segment_vertex_indices(a, points, arcs) else {
        return;
    };
    let Some((ca, _)) = arc_circle(a, points, arcs) else {
        return;
    };
    match target {
        ArcTarget::ProjectedCircle { center, .. } => {
            if !point_is_finite(center) {
                return;
            }
            let frames = snapshot_arc_frames(points, arcs);
            translate_arc_center(a, center, points, arcs, weights);
            refresh_other_arcs(points, arcs, &frames, Some(a), None);
        }
        ArcTarget::SketchArc(b) => {
            if a == b {
                return;
            }
            let Some((b0, b1)) = segment_vertex_indices(b, points, arcs) else {
                return;
            };
            let Some((cb, _)) = arc_circle(b, points, arcs) else {
                return;
            };
            let wa = 0.5 * (weights[a0] + weights[a1]);
            let wb = 0.5 * (weights[b0] + weights[b1]);
            let w_sum = wa + wb;
            if w_sum <= 0.0 {
                return;
            }
            let target_centre = add(scale(ca, wb / w_sum), scale(cb, wa / w_sum));
            let frames = snapshot_arc_frames(points, arcs);
            translate_arc_center(a, target_centre, points, arcs, weights);
            translate_arc_center(b, target_centre, points, arcs, weights);
            refresh_other_arcs(points, arcs, &frames, Some(a), Some(b));
        }
    }
}

fn project_radius(
    arc: usize,
    target_radius: f64,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    if !target_radius.is_finite() || target_radius <= 0.0 || !is_arc_segment(arc, arcs) {
        return;
    }
    let Some((i, j)) = segment_vertex_indices(arc, points, arcs) else {
        return;
    };
    let Some(arc_pos) = arcs.iter().position(|(after, _)| *after == arc) else {
        return;
    };
    let chord_len = points[i].distance(points[j]);
    if !chord_len.is_finite() || chord_len <= 1e-12 {
        return;
    }
    // When the chord fits inside diameter `2 * target_radius` (including semicircles),
    // adjust only the `through` point along the perpendicular bisector so endpoints stay put
    // and line constraints on adjacent segments do not fight the radius solve.
    if 2.0 * target_radius >= chord_len - 1e-9 {
        let half = 0.5 * chord_len;
        let dist_to_mid = (target_radius * target_radius - half * half)
            .max(0.0)
            .sqrt();
        let mid = points[i].midpoint(points[j]);
        if let Some(u) = normalized(sub(points[j], points[i])) {
            let n = left_normal(u);
            let through = arcs[arc_pos].1;
            let side = if dot(sub(through, mid), n) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            let sagitta = target_radius - dist_to_mid;
            let next_through = add(mid, scale(n, side * sagitta));
            if point_is_finite(next_through) {
                arcs[arc_pos].1 =
                    Point2::new(clean_zero(next_through.x), clean_zero(next_through.y));
            }
        }
        return;
    }

    if weights[i] > 0.0 || weights[j] > 0.0 {
        let frames = snapshot_arc_frames(points, arcs);
        scale_single_arc_to_radius(arc, target_radius, points, arcs, weights);
        refresh_other_arcs(points, arcs, &frames, Some(arc), None);
    }
}

pub(super) fn project_constraint(
    constraint: &SketchConstraint,
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    weights: &[f64],
) {
    match constraint.kind {
        ConstraintKind::Horizontal { segment } => {
            if let Some((i, j)) = segment_vertex_indices(segment, points, arcs) {
                project_axis_alignment(i, j, points, arcs, weights, true);
            }
        }
        ConstraintKind::Vertical { segment } => {
            if let Some((i, j)) = segment_vertex_indices(segment, points, arcs) {
                project_axis_alignment(i, j, points, arcs, weights, false);
            }
        }
        ConstraintKind::Distance { a, b, value } => {
            if a < points.len() && b < points.len() && a != b && value.is_finite() && value > 0.0 {
                let frames = snapshot_arc_frames(points, arcs);
                project_distance_pair(a, b, value, points, weights);
                refresh_other_arcs(points, arcs, &frames, None, None);
            }
        }
        ConstraintKind::Equal { a, b } => {
            if a == b {
                return;
            }
            let a_arc = is_arc_segment(a, arcs);
            let b_arc = is_arc_segment(b, arcs);
            if a_arc && b_arc {
                project_equal_arcs(a, b, points, arcs, weights);
            } else if !a_arc && !b_arc {
                project_equal_lines(a, b, points, arcs, weights);
            }
        }
        ConstraintKind::Concentric { a, b } => {
            project_concentric(a, b, points, arcs, weights);
        }
        ConstraintKind::Parallel { a, b } => {
            project_parallel_or_perpendicular(a, b, false, points, arcs, weights);
        }
        ConstraintKind::Perpendicular { a, b } => {
            project_parallel_or_perpendicular(a, b, true, points, arcs, weights);
        }
        ConstraintKind::Fixed { vertex, x, y } => {
            if vertex < points.len() && x.is_finite() && y.is_finite() {
                let target = Point2::new(clean_zero(x), clean_zero(y));
                if points[vertex] != target {
                    let frames = snapshot_arc_frames(points, arcs);
                    points[vertex] = target;
                    refresh_other_arcs(points, arcs, &frames, None, None);
                }
            }
        }
        ConstraintKind::Tangent { line, arc } => {
            project_tangent(line, arc, points, arcs, weights);
        }
        ConstraintKind::Radius { arc, value } => {
            project_radius(arc, value, points, arcs, weights);
        }
        ConstraintKind::Coincident { a, b } => {
            if a < points.len() && b < points.len() && a != b {
                let wa = weights[a];
                let wb = weights[b];
                let w_sum = wa + wb;
                if w_sum > 0.0 {
                    let frames = snapshot_arc_frames(points, arcs);
                    let target = add(scale(points[a], wb / w_sum), scale(points[b], wa / w_sum));
                    if wa > 0.0 {
                        points[a] = target;
                    }
                    if wb > 0.0 {
                        points[b] = target;
                    }
                    refresh_other_arcs(points, arcs, &frames, None, None);
                }
            }
        }
        ConstraintKind::Angle { .. } => {}
    }
}

fn line_endpoints(
    segment: usize,
    points: &[Point2],
    arcs: &[(usize, Point2)],
    explicit_lines: Option<&[[usize; 2]]>,
) -> Option<(Point2, Point2)> {
    if let Some(lines) = explicit_lines {
        let &[a, b] = lines.get(segment)?;
        return Some((*points.get(a)?, *points.get(b)?));
    }
    segment_endpoints(segment, points, arcs)
}

pub(super) fn constraint_residual(
    constraint: &SketchConstraint,
    points: &[Point2],
    arcs: &[(usize, Point2)],
    explicit_lines: Option<&[[usize; 2]]>,
) -> f64 {
    match constraint.kind {
        ConstraintKind::Horizontal { segment } => {
            let Some((from, to)) = line_endpoints(segment, points, arcs, explicit_lines) else {
                return 0.0;
            };
            (to.y - from.y).abs()
        }
        ConstraintKind::Vertical { segment } => {
            let Some((from, to)) = line_endpoints(segment, points, arcs, explicit_lines) else {
                return 0.0;
            };
            (to.x - from.x).abs()
        }
        ConstraintKind::Distance { a, b, value } => {
            let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) else {
                return 0.0;
            };
            (pa.distance(pb) - value).abs()
        }
        ConstraintKind::Equal { a, b } => {
            let a_arc = is_arc_segment(a, arcs);
            let b_arc = is_arc_segment(b, arcs);
            if a_arc && b_arc {
                match (arc_circle(a, points, arcs), arc_circle(b, points, arcs)) {
                    (Some((_, ra)), Some((_, rb))) => (ra - rb).abs(),
                    _ => 1.0,
                }
            } else if !a_arc && !b_arc {
                match (
                    line_endpoints(a, points, arcs, explicit_lines),
                    line_endpoints(b, points, arcs, explicit_lines),
                ) {
                    (Some((a0, a1)), Some((b0, b1))) => (a0.distance(a1) - b0.distance(b1)).abs(),
                    _ => 0.0,
                }
            } else {
                1.0
            }
        }
        ConstraintKind::Concentric { a, b } => {
            let Some((ca, _)) = arc_circle(a, points, arcs) else {
                return 1.0;
            };
            match b {
                ArcTarget::ProjectedCircle { center, .. } => ca.distance(center),
                ArcTarget::SketchArc(b_idx) => match arc_circle(b_idx, points, arcs) {
                    Some((cb, _)) => ca.distance(cb),
                    None => 1.0,
                },
            }
        }
        ConstraintKind::Parallel { a, b } => {
            if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return 1.0;
            }
            let (Some((a0, a1)), Some((b0, b1))) = (
                line_endpoints(a, points, arcs, explicit_lines),
                line_endpoints(b, points, arcs, explicit_lines),
            ) else {
                return 0.0;
            };
            match (normalized(sub(a1, a0)), normalized(sub(b1, b0))) {
                (Some(ua), Some(ub)) => cross(ua, ub).abs(),
                _ => 1.0,
            }
        }
        ConstraintKind::Perpendicular { a, b } => {
            if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                return 1.0;
            }
            let (Some((a0, a1)), Some((b0, b1))) = (
                line_endpoints(a, points, arcs, explicit_lines),
                line_endpoints(b, points, arcs, explicit_lines),
            ) else {
                return 0.0;
            };
            match (normalized(sub(a1, a0)), normalized(sub(b1, b0))) {
                (Some(ua), Some(ub)) => dot(ua, ub).abs(),
                _ => 1.0,
            }
        }
        ConstraintKind::Fixed { vertex, x, y } => {
            let Some(&pt) = points.get(vertex) else {
                return 0.0;
            };
            pt.distance(Point2::new(x, y))
        }
        ConstraintKind::Tangent { line, arc } => {
            if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
                return 1.0;
            }
            match point_to_line_signed_clearance(arc, line, points, arcs) {
                Some(clearance) => clearance.abs(),
                None => 1.0,
            }
        }
        ConstraintKind::Radius { arc, value } => {
            if !is_arc_segment(arc, arcs) || !value.is_finite() || value <= 0.0 {
                return 1.0;
            }
            match arc_circle(arc, points, arcs) {
                Some((_, radius)) => (radius - value).abs(),
                None => 1.0,
            }
        }
        ConstraintKind::Coincident { a, b } => {
            let (Some(&pa), Some(&pb)) = (points.get(a), points.get(b)) else {
                return 0.0;
            };
            pa.distance(pb)
        }
        ConstraintKind::Angle { a, b, value } => {
            if a == b
                || is_arc_segment(a, arcs)
                || is_arc_segment(b, arcs)
                || !value.is_finite()
                || !(0.0..=180.0).contains(&value)
            {
                return 1.0;
            }
            let (Some((a0, a1)), Some((b0, b1))) = (
                line_endpoints(a, points, arcs, explicit_lines),
                line_endpoints(b, points, arcs, explicit_lines),
            ) else {
                return 0.0;
            };
            match (normalized(sub(a1, a0)), normalized(sub(b1, b0))) {
                (Some(ua), Some(ub)) => {
                    let theta = cross(ua, ub).atan2(dot(ua, ub)).abs();
                    (theta - value.to_radians()).abs()
                }
                _ => 1.0,
            }
        }
    }
}

pub(super) fn max_constraint_residual(
    points: &[Point2],
    arcs: &[(usize, Point2)],
    constraints: &[SketchConstraint],
    explicit_lines: Option<&[[usize; 2]]>,
) -> f64 {
    let mut max_err = 0.0_f64;
    for constraint in constraints {
        let err = constraint_residual(constraint, points, arcs, explicit_lines);
        if !err.is_finite() {
            return f64::INFINITY;
        }
        max_err = max_err.max(err);
    }
    max_err
}

pub(super) fn all_finite(points: &[Point2], arcs: &[(usize, Point2)]) -> bool {
    points.iter().all(|p| point_is_finite(*p)) && arcs.iter().all(|(_, p)| point_is_finite(*p))
}

pub(super) fn central_diff_arc_rows(
    points: &[Point2],
    vertex_indices: &[usize],
    eval: impl Fn(&[Point2]) -> Option<Vec<f64>>,
    row_count: usize,
) -> Vec<Vec<f64>> {
    let cols = 2 * points.len();
    let mut rows = vec![vec![0.0; cols]; row_count];
    let mut scratch = points.to_vec();
    for &v in vertex_indices {
        if v >= points.len() {
            continue;
        }
        let scale_v = points[v].x.abs().max(points[v].y.abs()).max(1.0);
        let h = 1e-5 * scale_v;
        for axis in 0..2 {
            let orig = if axis == 0 {
                scratch[v].x
            } else {
                scratch[v].y
            };
            if axis == 0 {
                scratch[v].x = orig + h;
            } else {
                scratch[v].y = orig + h;
            }
            let plus = eval(&scratch);
            if axis == 0 {
                scratch[v].x = orig - h;
            } else {
                scratch[v].y = orig - h;
            }
            let minus = eval(&scratch);
            if axis == 0 {
                scratch[v].x = orig;
            } else {
                scratch[v].y = orig;
            }
            if let (Some(vp), Some(vm)) = (plus, minus) {
                for r in 0..row_count {
                    let deriv = (vp[r] - vm[r]) / (2.0 * h);
                    if deriv.is_finite() {
                        rows[r][2 * v + axis] = deriv;
                    }
                }
            }
        }
    }
    rows
}

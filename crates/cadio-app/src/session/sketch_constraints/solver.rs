//! Sketch constraint solvers (`solve_constraints`, `solve_constraints_with_options`, `solve_mixed_system2`).

use std::collections::{BTreeMap, BTreeSet};

use cadio_kernel::constraint::{Point2 as KernelPoint2, SketchSystem2, SolveOptions};

use super::project::{
    all_finite, max_constraint_residual, project_constraint, snapshot_arc_frames,
};
use super::*;

/// Solve `points` and `arcs` against `constraints` using
/// [`cadio_kernel::constraint::SketchSystem2`] with default [`SolveOptions`].
pub fn solve_constraints(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
) -> SolveReport {
    solve_constraints_with_options(
        points,
        arcs,
        constraints,
        anchored_vertices,
        pinned,
        &SolveOptions::default(),
    )
}

/// Solve `points` and `arcs` (mixed straight segments and circular arcs) against
/// `constraints` via [`cadio_kernel::constraint::SketchSystem2`], reporting DOF, rank,
/// residual, iteration count, and [`ConstraintStatus`].
pub fn solve_constraints_with_options(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
    options: &SolveOptions,
) -> SolveReport {
    solve_mixed_system2(
        points,
        arcs,
        None,
        &[],
        constraints,
        anchored_vertices,
        pinned,
        options,
    )
}

/// Solve mixed 2D geometry (`points`, optional explicit `lines`, `arcs`, and standalone
/// `circles`) against `constraints` via [`cadio_kernel::constraint::SketchSystem2`].
#[allow(clippy::too_many_arguments)]
pub fn solve_mixed_system2(
    points: &mut [Point2],
    arcs: &mut [(usize, Point2)],
    explicit_lines: Option<&[[usize; 2]]>,
    circles: &[(Point2, f64)],
    constraints: &[SketchConstraint],
    anchored_vertices: &[usize],
    pinned: Option<usize>,
    options: &SolveOptions,
) -> SolveReport {
    let mut had_non_finite = false;
    for pt in points.iter_mut() {
        if !point_is_finite(*pt) {
            *pt = Point2::new(0.0, 0.0);
            had_non_finite = true;
        }
    }
    for (_, through) in arcs.iter_mut() {
        if !point_is_finite(*through) {
            *through = Point2::new(0.0, 0.0);
            had_non_finite = true;
        }
    }
    for &(center, radius) in circles {
        if !point_is_finite(center) || !radius.is_finite() || radius <= 0.0 {
            had_non_finite = true;
        }
    }

    if points.is_empty() && circles.is_empty() {
        return SolveReport {
            status: if had_non_finite {
                ConstraintStatus::Inconsistent
            } else {
                ConstraintStatus::UnderConstrained(0)
            },
            dof: 0,
            rank: 0,
            residual: if had_non_finite { 1.0 } else { 0.0 },
            iterations: 0,
            conflicting_constraints: Vec::new(),
            redundant_constraints: Vec::new(),
            conflict_sources: Vec::new(),
        };
    }

    let mut weights = vec![1.0; points.len()];
    for &anchor in anchored_vertices {
        if anchor < weights.len() {
            weights[anchor] = 0.0;
        }
    }
    for constraint in constraints {
        if let ConstraintKind::Fixed { vertex, .. } = constraint.kind
            && vertex < weights.len()
        {
            weights[vertex] = 0.0;
        }
    }
    if let Some(dragged) = pinned
        && dragged < weights.len()
        && weights[dragged] > 0.0
    {
        weights[dragged] = PINNED_VERTEX_WEIGHT;
    }

    // Snapshot original arc turn & chord orientation so reconstructed `through` points keep
    // their side of the chord after `SketchSystem2` updates circle centers/radii.
    let orig_turns: BTreeMap<usize, Turn> = arcs
        .iter()
        .filter_map(|&(seg_idx, through)| {
            let (from, to) = segment_endpoints(seg_idx, points, arcs)?;
            match Segment::arc_through(from, through, to).ok()? {
                Segment::Arc { turn, .. } => Some((seg_idx, turn)),
                Segment::Line { .. } => None,
            }
        })
        .collect();

    // Warm-start the nonlinear solve without moving external anchors.
    let mut last_finite_pts = points.to_vec();
    let mut last_finite_arcs = arcs.to_vec();
    if !constraints.is_empty() && explicit_lines.is_none() {
        for _ in 0..16 {
            let err = max_constraint_residual(points, arcs, constraints, explicit_lines);
            if !err.is_finite() || err < EARLY_STOP_TOL {
                had_non_finite |= !err.is_finite();
                break;
            }
            let movable = |constraint: &&SketchConstraint| {
                !matches!(constraint.kind, ConstraintKind::Fixed { vertex, .. }
                    if anchored_vertices.contains(&vertex))
            };
            for constraint in constraints.iter().filter(movable) {
                project_constraint(constraint, points, arcs, &weights);
            }
            if constraints.len() > 1 {
                for constraint in constraints.iter().rev().filter(movable) {
                    project_constraint(constraint, points, arcs, &weights);
                }
            }
            if !all_finite(points, arcs) {
                points.copy_from_slice(&last_finite_pts);
                arcs.copy_from_slice(&last_finite_arcs);
                had_non_finite = true;
                break;
            }
            last_finite_pts.copy_from_slice(points);
            last_finite_arcs.copy_from_slice(arcs);
        }
    }

    // Build and solve the exact coupled nonlinear system via `SketchSystem2`.
    let mut sys = SketchSystem2::new();
    for pt in points.iter() {
        if sys.add_point(pt.x, pt.y).is_err() {
            had_non_finite = true;
            let _ = sys.add_point(0.0, 0.0);
        }
    }

    let seg_count = segment_count(points, arcs);
    let mut seg_lines: BTreeMap<usize, usize> = BTreeMap::new();
    let mut arc_circles: BTreeMap<usize, usize> = BTreeMap::new();

    if let Some(line_pairs) = explicit_lines {
        for (idx, &[a, b]) in line_pairs.iter().enumerate() {
            if let Ok(lid) = sys.add_line(a, b) {
                seg_lines.insert(idx, lid);
            } else {
                had_non_finite = true;
            }
        }
    }

    for &(center, radius) in circles {
        if point_is_finite(center) && radius.is_finite() && radius > 0.0 {
            let _ = sys.add_circle(center.x, center.y, radius);
        } else {
            had_non_finite = true;
        }
    }

    // Identify which arc segments participate in circle constraints so passive unreferenced
    // fillet/slot arcs preserve their chord-frame bulge without adding spurious circle DOFs.
    let mut active_arc_segs: BTreeSet<usize> = BTreeSet::new();
    for c in constraints {
        match c.kind {
            ConstraintKind::Equal { a, b } => {
                if is_arc_segment(a, arcs) && is_arc_segment(b, arcs) {
                    active_arc_segs.insert(a);
                    active_arc_segs.insert(b);
                }
            }
            ConstraintKind::Concentric { a, b } => {
                if is_arc_segment(a, arcs) {
                    active_arc_segs.insert(a);
                }
                if let ArcTarget::SketchArc(b_idx) = b
                    && is_arc_segment(b_idx, arcs)
                {
                    active_arc_segs.insert(b_idx);
                }
            }
            ConstraintKind::Tangent { arc, .. } | ConstraintKind::Radius { arc, .. }
                if is_arc_segment(arc, arcs) =>
            {
                active_arc_segs.insert(arc);
            }
            _ => {}
        }
    }

    for seg in 0..seg_count {
        let Some((a, b)) = segment_vertex_indices(seg, points, arcs) else {
            continue;
        };
        if active_arc_segs.contains(&seg) {
            if let Some((centre, radius)) = arc_circle(seg, points, arcs)
                && let Ok(cid) = sys.add_circle(centre.x, centre.y, radius.max(1e-6))
            {
                let _ = sys.point_on_circle(a, cid);
                let _ = sys.point_on_circle(b, cid);
                arc_circles.insert(seg, cid);
            } else {
                had_non_finite = true;
            }
        } else if explicit_lines.is_none()
            && !is_arc_segment(seg, arcs)
            && let Ok(lid) = sys.add_line(a, b)
        {
            seg_lines.insert(seg, lid);
        }
    }

    // Deduplicated anchor / fixed point constraints. If an explicit `Fixed` constraint already
    // pins an anchored vertex at the same coordinates, let the explicit constraint own it so no
    // spurious redundant row is emitted.
    let explicit_fixed_same = |anchor: usize| -> bool {
        let pt = points[anchor];
        constraints.iter().any(|c| {
            matches!(
                c.kind,
                ConstraintKind::Fixed { vertex, x, y }
                    if vertex == anchor
                        && (x - pt.x).abs() <= 1e-12
                        && (y - pt.y).abs() <= 1e-12
            )
        })
    };
    let mut fixed_vertices: BTreeSet<usize> = BTreeSet::new();
    for &anchor in anchored_vertices {
        if anchor < points.len() && !explicit_fixed_same(anchor) && fixed_vertices.insert(anchor) {
            let _ = sys.fixed_point(
                anchor,
                KernelPoint2::new(points[anchor].x, points[anchor].y),
            );
        }
    }
    // Fixed points are emitted before the remaining sketch relations. A radius
    // or concentric relation can emit several auxiliary kernel constraints.
    // Track range starts so an anchor without a sketch owner stays unassigned.
    let mut sources = Vec::with_capacity(constraints.len());
    for (index, c) in constraints.iter().enumerate() {
        if let ConstraintKind::Fixed { vertex, x, y } = c.kind {
            sources.push((sys.constraints().len(), index));
            if vertex < points.len() && x.is_finite() && y.is_finite() {
                // Keep duplicate explicit targets so the solver can report conflicts.
                let _ = sys.fixed_point(vertex, KernelPoint2::new(x, y));
            } else {
                had_non_finite = true;
            }
        }
    }

    // Helper closure for attaching a 0-redundancy center point `M` to circle `cid` via two
    // orthogonal chords whose midpoints are `M`.
    let attach_circle_center = |sys: &mut SketchSystem2, cid: usize, center_pt: usize| {
        let Ok(c) = sys.circle(cid) else {
            return;
        };
        let r = c.r.max(1e-3);
        let (Ok(p1), Ok(q1), Ok(p2), Ok(q2)) = (
            sys.add_point(c.cx - r, c.cy),
            sys.add_point(c.cx + r, c.cy),
            sys.add_point(c.cx, c.cy - r),
            sys.add_point(c.cx, c.cy + r),
        ) else {
            return;
        };
        let (Ok(d1), Ok(d2)) = (sys.add_line(p1, q1), sys.add_line(p2, q2)) else {
            return;
        };
        let _ = sys.point_on_circle(p1, cid);
        let _ = sys.point_on_circle(q1, cid);
        let _ = sys.point_on_circle(p2, cid);
        let _ = sys.point_on_circle(q2, cid);
        let _ = sys.midpoint(center_pt, d1);
        let _ = sys.midpoint(center_pt, d2);
        let _ = sys.horizontal(d1);
        let _ = sys.vertical(d2);
    };

    // Track per-circle shared center points so Concentric chains reuse one center point.
    let mut circle_centers: BTreeMap<usize, usize> = BTreeMap::new();
    let ensure_line = |sys: &mut SketchSystem2,
                       seg_lines: &mut BTreeMap<usize, usize>,
                       seg: usize,
                       points: &[Point2],
                       arcs: &[(usize, Point2)]|
     -> Option<usize> {
        if let Some(&lid) = seg_lines.get(&seg) {
            return Some(lid);
        }
        let (a, b) = segment_vertex_indices(seg, points, arcs)?;
        let lid = sys.add_line(a, b).ok()?;
        seg_lines.insert(seg, lid);
        Some(lid)
    };

    for (index, c) in constraints.iter().enumerate() {
        if matches!(c.kind, ConstraintKind::Fixed { .. }) {
            continue;
        }
        sources.push((sys.constraints().len(), index));
        match c.kind {
            ConstraintKind::Horizontal { segment } => {
                if let Some(lid) = ensure_line(&mut sys, &mut seg_lines, segment, points, arcs) {
                    let _ = sys.horizontal(lid);
                }
            }
            ConstraintKind::Vertical { segment } => {
                if let Some(lid) = ensure_line(&mut sys, &mut seg_lines, segment, points, arcs) {
                    let _ = sys.vertical(lid);
                }
            }
            ConstraintKind::Distance { a, b, value } => {
                if a < points.len()
                    && b < points.len()
                    && a != b
                    && value.is_finite()
                    && value > 0.0
                {
                    let _ = sys.distance(a, b, value);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Equal { a, b } => {
                if a == b {
                    had_non_finite = true;
                    continue;
                }
                let a_arc = is_arc_segment(a, arcs);
                let b_arc = is_arc_segment(b, arcs);
                if !a_arc && !b_arc {
                    if let (Some(la), Some(lb)) = (
                        ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                        ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                    ) {
                        let _ = sys.equal_length(la, lb);
                    }
                } else if a_arc
                    && b_arc
                    && let (Some(&ca), Some(&cb)) = (arc_circles.get(&a), arc_circles.get(&b))
                {
                    let _ = sys.equal_radius(ca, cb);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Concentric { a, b } => {
                let Some(&ca) = arc_circles.get(&a) else {
                    had_non_finite = true;
                    continue;
                };
                match b {
                    ArcTarget::ProjectedCircle { center, .. } => {
                        if !point_is_finite(center) {
                            had_non_finite = true;
                            continue;
                        }
                        let center_pt = if let Some(&pt_id) = circle_centers.get(&ca) {
                            pt_id
                        } else if let Ok(pt_id) = sys.add_point(center.x, center.y) {
                            attach_circle_center(&mut sys, ca, pt_id);
                            circle_centers.insert(ca, pt_id);
                            pt_id
                        } else {
                            continue;
                        };
                        let _ = sys.fixed_point(center_pt, KernelPoint2::new(center.x, center.y));
                    }
                    ArcTarget::SketchArc(b_idx) => {
                        if a == b_idx {
                            had_non_finite = true;
                            continue;
                        }
                        let Some(&cb) = arc_circles.get(&b_idx) else {
                            had_non_finite = true;
                            continue;
                        };
                        if let Some(&center_pt) = circle_centers.get(&ca) {
                            match circle_centers.entry(cb) {
                                std::collections::btree_map::Entry::Vacant(entry) => {
                                    attach_circle_center(&mut sys, cb, center_pt);
                                    entry.insert(center_pt);
                                }
                                std::collections::btree_map::Entry::Occupied(entry) => {
                                    let other_pt = *entry.get();
                                    if other_pt != center_pt {
                                        let _ = sys.coincident(center_pt, other_pt);
                                    }
                                }
                            }
                        } else if let Some(&center_pt) = circle_centers.get(&cb) {
                            attach_circle_center(&mut sys, ca, center_pt);
                            circle_centers.insert(ca, center_pt);
                        } else if let Ok(c_data) = sys.circle(ca)
                            && let Ok(center_pt) = sys.add_point(c_data.cx, c_data.cy)
                        {
                            attach_circle_center(&mut sys, ca, center_pt);
                            attach_circle_center(&mut sys, cb, center_pt);
                            circle_centers.insert(ca, center_pt);
                            circle_centers.insert(cb, center_pt);
                        }
                    }
                }
            }
            ConstraintKind::Parallel { a, b } => {
                if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(la), Some(lb)) = (
                    ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                    ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                ) {
                    let _ = sys.parallel(la, lb);
                }
            }
            ConstraintKind::Perpendicular { a, b } => {
                if a == b || is_arc_segment(a, arcs) || is_arc_segment(b, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(la), Some(lb)) = (
                    ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                    ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                ) {
                    let _ = sys.perpendicular(la, lb);
                }
            }
            ConstraintKind::Fixed { .. } => {}
            ConstraintKind::Tangent { line, arc } => {
                if line == arc || is_arc_segment(line, arcs) || !is_arc_segment(arc, arcs) {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(lid), Some(&cid)) = (
                    ensure_line(&mut sys, &mut seg_lines, line, points, arcs),
                    arc_circles.get(&arc),
                ) {
                    // When the tangent line shares exactly one endpoint `shared_v` with the arc,
                    // `PointOnCircle(shared_v, cid)` already holds. At exact tangency, the
                    // `dist(center, line) - r = 0` residual has zero first derivative w.r.t. line
                    // angle (its gradient matches `PointOnCircle(shared_v, cid)`), causing a
                    // rank-deficient Jacobian. Enforcing `line ⊥ radius(center, shared_v)` is
                    // geometrically equivalent (`|V - O| = r` and `L ⊥ OV` iff `dist(O, L) = r`)
                    // while preserving full first-order rank and accurate DOF counting.
                    let shared_vertex = sys
                        .line(lid)
                        .ok()
                        .map(|l| l.endpoints())
                        .zip(segment_vertex_indices(arc, points, arcs))
                        .and_then(|((la, lb), (aa, ab))| {
                            let a_shared = la == aa || la == ab;
                            let b_shared = lb == aa || lb == ab;
                            match (a_shared, b_shared) {
                                (true, false) => Some(la),
                                (false, true) => Some(lb),
                                _ => None,
                            }
                        });
                    if let Some(shared_v) = shared_vertex {
                        let center_pt = if let Some(&pt_id) = circle_centers.get(&cid) {
                            Some(pt_id)
                        } else if let Ok(c_data) = sys.circle(cid)
                            && let Ok(pt_id) = sys.add_point(c_data.cx, c_data.cy)
                        {
                            attach_circle_center(&mut sys, cid, pt_id);
                            circle_centers.insert(cid, pt_id);
                            Some(pt_id)
                        } else {
                            None
                        };
                        if let Some(center_pt) = center_pt
                            && let Ok(rad_line) = sys.add_line(center_pt, shared_v)
                        {
                            let _ = sys.perpendicular(lid, rad_line);
                        } else {
                            had_non_finite = true;
                        }
                    } else {
                        let _ = sys.tangent_line_circle(lid, cid);
                    }
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Radius { arc, value } => {
                if !value.is_finite() || value <= 0.0 {
                    had_non_finite = true;
                    continue;
                }
                let Some(&cid) = arc_circles.get(&arc) else {
                    had_non_finite = true;
                    continue;
                };
                // Reference circle of exact radius `value` pinned by 3 fixed points (0 extra DOF).
                if let (Ok(q0), Ok(q1), Ok(q2), Ok(ref_c)) = (
                    sys.add_point(0.0, value),
                    sys.add_point(value, 0.0),
                    sys.add_point(-value, 0.0),
                    sys.add_circle(0.0, 0.0, value),
                ) {
                    let _ = sys.fixed_point(q0, KernelPoint2::new(0.0, value));
                    let _ = sys.fixed_point(q1, KernelPoint2::new(value, 0.0));
                    let _ = sys.fixed_point(q2, KernelPoint2::new(-value, 0.0));
                    let _ = sys.point_on_circle(q0, ref_c);
                    let _ = sys.point_on_circle(q1, ref_c);
                    let _ = sys.point_on_circle(q2, ref_c);
                    let _ = sys.equal_radius(cid, ref_c);
                }
            }
            ConstraintKind::Coincident { a, b } => {
                if a < points.len() && b < points.len() && a != b {
                    let _ = sys.coincident(a, b);
                } else {
                    had_non_finite = true;
                }
            }
            ConstraintKind::Angle { a, b, value } => {
                if a == b
                    || is_arc_segment(a, arcs)
                    || is_arc_segment(b, arcs)
                    || !value.is_finite()
                    || !(0.0..=180.0).contains(&value)
                {
                    had_non_finite = true;
                    continue;
                }
                if let (Some(la), Some(lb)) = (
                    ensure_line(&mut sys, &mut seg_lines, a, points, arcs),
                    ensure_line(&mut sys, &mut seg_lines, b, points, arcs),
                ) {
                    let _ = sys.angle(la, lb, value.to_radians());
                }
            }
        }
    }

    let frames = snapshot_arc_frames(points, arcs);
    let kernel_report = match sys.solve(options) {
        Ok(report) => report,
        Err(_) => {
            return SolveReport {
                status: ConstraintStatus::Inconsistent,
                dof: 0,
                rank: 0,
                residual: 1.0,
                iterations: 0,
                conflicting_constraints: Vec::new(),
                redundant_constraints: Vec::new(),
                conflict_sources: Vec::new(),
            };
        }
    };

    // Write back solved point positions and reconstruct arc `through` midpoints.
    let solved_pts = sys.points();
    for (idx, pt) in points.iter_mut().enumerate() {
        if let Some(sp) = solved_pts.get(idx)
            && sp.x.is_finite()
            && sp.y.is_finite()
        {
            let snap_zero = |v: f64| if v.abs() <= 1e-12 { 0.0 } else { clean_zero(v) };
            if anchored_vertices.contains(&idx) {
                *pt = Point2::new(clean_zero(pt.x), clean_zero(pt.y));
            } else {
                *pt = Point2::new(snap_zero(sp.x), snap_zero(sp.y));
            }
        } else {
            had_non_finite = true;
        }
    }

    // Update active circles' `through` points from solved `Circle2` centers/radii.
    let n_pts = points.len();
    for (arc_pos, (seg_idx, through)) in arcs.iter_mut().enumerate() {
        if let Some(&cid) = arc_circles.get(seg_idx)
            && let Ok(c) = sys.circle(cid)
            && n_pts >= 2
            && *seg_idx < n_pts
        {
            let a = *seg_idx;
            let b = (*seg_idx + 1) % n_pts;
            let turn = orig_turns.get(seg_idx).copied().unwrap_or(Turn::Ccw);
            let candidate =
                arc_through_midpoint(Point2::new(c.cx, c.cy), c.r, points[a], points[b], turn);
            if point_is_finite(candidate) {
                *through = candidate;
            }
        } else if let Some(frame) = frames.get(arc_pos) {
            let from = points[frame.from_idx];
            let to = points[frame.to_idx];
            if from != frame.old_from || to != frame.old_to {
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
                    let next_t = add(mid, rel);
                    if point_is_finite(next_t) {
                        *through = next_t;
                    }
                }
            }
        }
    }

    let model_residual = max_constraint_residual(points, arcs, constraints, explicit_lines);
    let residual = if model_residual.is_finite() {
        model_residual.max(kernel_report.residual)
    } else {
        had_non_finite = true;
        1.0
    };

    let (conflicting_constraints, redundant_constraints) = match &kernel_report.status {
        KernelConstraintStatus::Inconsistent {
            conflicting_constraints,
            ..
        } => (conflicting_constraints.clone(), Vec::new()),
        KernelConstraintStatus::OverConstrained {
            redundant_constraints,
        } => (Vec::new(), redundant_constraints.clone()),
        _ => (Vec::new(), Vec::new()),
    };

    let status = if had_non_finite
        || matches!(
            kernel_report.status,
            KernelConstraintStatus::Inconsistent { .. }
        )
        || residual > RESIDUAL_TOL
    {
        ConstraintStatus::Inconsistent
    } else if matches!(
        kernel_report.status,
        KernelConstraintStatus::OverConstrained { .. }
    ) {
        ConstraintStatus::OverConstrained
    } else if kernel_report.dof == 0 {
        ConstraintStatus::FullyConstrained
    } else {
        ConstraintStatus::UnderConstrained(kernel_report.dof)
    };

    let conflict_sources = conflicting_constraints
        .iter()
        .filter_map(|&id| {
            let end = sources.partition_point(|&(start, _)| start <= id);
            sources[..end].last().map(|&(_, index)| index)
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    SolveReport {
        status,
        conflict_sources,
        dof: kernel_report.dof,
        rank: kernel_report.rank,
        residual,
        iterations: kernel_report.iterations,
        conflicting_constraints,
        redundant_constraints,
    }
}

use super::{SketchSnapKind, clean_sketch_zero, resolve_sketch_snap_with_refs};
/// Specific geometric target inferred from an active snap for auto-constraint persistence.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum InferredSnapTarget {
    Horizontal,
    Vertical,
    Parallel { ref_segment: usize },
    Perpendicular { ref_segment: usize },
    Tangent { arc_segment: usize },
    Midpoint(cadio_model::Point2),
    Coincident(cadio_model::Point2),
}

pub(crate) fn clean_point(pt: cadio_model::Point2) -> cadio_model::Point2 {
    cadio_model::Point2::new(clean_sketch_zero(pt.x), clean_sketch_zero(pt.y))
}

fn snap_round_dir_point(
    prev: cadio_model::Point2,
    dir: cadio_model::Point2,
    along: f64,
) -> cadio_model::Point2 {
    clean_point(cadio_model::Point2::new(
        prev.x + dir.x * along,
        prev.y + dir.y * along,
    ))
}

fn arc_tangent_at_end(
    from: cadio_model::Point2,
    through: cadio_model::Point2,
    to: cadio_model::Point2,
) -> Option<cadio_model::Point2> {
    let seg = cadio_model::Segment::arc_through(from, through, to).ok()?;
    let cadio_model::Segment::Arc { centre, turn, .. } = seg else {
        return None;
    };
    let rx = to.x - centre.x;
    let ry = to.y - centre.y;
    let r_len = rx.hypot(ry);
    if !r_len.is_finite() || r_len <= 1e-9 {
        return None;
    }
    let ux = rx / r_len;
    let uy = ry / r_len;
    Some(match turn {
        cadio_model::Turn::Ccw => cadio_model::Point2::new(-uy, ux),
        cadio_model::Turn::Cw => cadio_model::Point2::new(uy, -ux),
    })
}

fn project_point_onto_segment_interior(
    pt: cadio_model::Point2,
    a: cadio_model::Point2,
    b: cadio_model::Point2,
) -> Option<(f64, cadio_model::Point2)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if !len_sq.is_finite() || len_sq <= 1e-9 {
        return None;
    }
    let t = ((pt.x - a.x) * dx + (pt.y - a.y) * dy) / len_sq;
    if !(0.05..=0.95).contains(&t) {
        return None;
    }
    let proj = cadio_model::Point2::new(a.x + dx * t, a.y + dy * t);
    Some((pt.distance(proj), clean_point(proj)))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn resolve_sketch_snap_detailed(
    raw: cadio_model::Point2,
    screen: (f32, f32),
    first_screen: Option<(f32, f32)>,
    points: &[cadio_model::Point2],
    arcs: &[(usize, cadio_model::Point2)],
    arc_armed: bool,
    suppress_segment_snap: bool,
    shift: bool,
    grid_snap: bool,
    ref_endpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_midpoints: &[(cadio_model::Point2, Option<(f32, f32)>)],
    ref_segments: &[(cadio_model::Point2, cadio_model::Point2)],
    plane_snap_tol: f64,
) -> (
    cadio_model::Point2,
    Option<SketchSnapKind>,
    Option<InferredSnapTarget>,
) {
    let (base_pt, base_kind) = resolve_sketch_snap_with_refs(
        raw,
        screen,
        first_screen,
        points,
        suppress_segment_snap,
        shift,
        grid_snap,
        ref_endpoints,
        ref_midpoints,
        plane_snap_tol,
    );

    match base_kind {
        Some(SketchSnapKind::CloseLoop) => {
            return (
                base_pt,
                Some(SketchSnapKind::CloseLoop),
                Some(InferredSnapTarget::Coincident(base_pt)),
            );
        }
        Some(SketchSnapKind::Endpoint) => {
            return (
                base_pt,
                Some(SketchSnapKind::Endpoint),
                Some(InferredSnapTarget::Coincident(base_pt)),
            );
        }
        Some(SketchSnapKind::Midpoint) => {
            return (
                base_pt,
                Some(SketchSnapKind::Midpoint),
                Some(InferredSnapTarget::Midpoint(base_pt)),
            );
        }
        Some(SketchSnapKind::Origin) => {
            return (base_pt, Some(SketchSnapKind::Origin), None);
        }
        Some(SketchSnapKind::Horizontal) => {
            let refined = if !suppress_segment_snap
                && points.len() >= 3
                && let Some(first) = points.first().copied()
                && (raw.x - first.x).abs() <= 0.08
            {
                cadio_model::Point2::new(clean_sketch_zero(first.x), base_pt.y)
            } else {
                base_pt
            };
            return (
                refined,
                Some(SketchSnapKind::Horizontal),
                Some(InferredSnapTarget::Horizontal),
            );
        }
        Some(SketchSnapKind::Vertical) => {
            let refined = if !suppress_segment_snap
                && points.len() >= 3
                && let Some(first) = points.first().copied()
                && (raw.y - first.y).abs() <= 0.08
            {
                cadio_model::Point2::new(base_pt.x, clean_sketch_zero(first.y))
            } else {
                base_pt
            };
            return (
                refined,
                Some(SketchSnapKind::Vertical),
                Some(InferredSnapTarget::Vertical),
            );
        }
        _ => {}
    }

    let dir_tol = 0.08_f64.min(plane_snap_tol);
    if !arc_armed
        && !suppress_segment_snap
        && !shift
        && let Some(prev) = points.last().copied()
        && prev.distance(raw) >= 0.2
    {
        let dx = raw.x - prev.x;
        let dy = raw.y - prev.y;

        // Tangent snap leaving an immediately preceding arc segment.
        if points.len() >= 2 {
            let prev_seg = points.len() - 2;
            if let Some(&(_, through)) = arcs.iter().find(|(after, _)| *after == prev_seg)
                && let Some(tan_dir) = arc_tangent_at_end(points[prev_seg], through, prev)
            {
                let perp_dist = (dx * tan_dir.y - dy * tan_dir.x).abs();
                let along = dx * tan_dir.x + dy * tan_dir.y;
                if perp_dist <= dir_tol && along.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, tan_dir, along),
                        Some(SketchSnapKind::Tangent),
                        Some(InferredSnapTarget::Tangent {
                            arc_segment: prev_seg,
                        }),
                    );
                }
            }
        }

        // Perpendicular and Parallel snaps relative to non-axis-aligned prior straight segments.
        if points.len() >= 2 {
            for seg_idx in (0..=(points.len() - 2)).rev() {
                if arcs.iter().any(|(after, _)| *after == seg_idx) {
                    continue;
                }
                let a = points[seg_idx];
                let b = points[seg_idx + 1];
                let sdx = b.x - a.x;
                let sdy = b.y - a.y;
                let slen = sdx.hypot(sdy);
                if !slen.is_finite() || slen <= 1e-6 {
                    continue;
                }
                let u = cadio_model::Point2::new(sdx / slen, sdy / slen);
                if u.x.abs() < 1e-4 || u.y.abs() < 1e-4 {
                    continue;
                }
                let n = cadio_model::Point2::new(-u.y, u.x);
                let perp_err = (dx * u.x + dy * u.y).abs();
                let along_perp = dx * n.x + dy * n.y;
                if perp_err <= dir_tol && along_perp.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, n, along_perp),
                        Some(SketchSnapKind::Perpendicular),
                        Some(InferredSnapTarget::Perpendicular {
                            ref_segment: seg_idx,
                        }),
                    );
                }
                let par_err = (dx * u.y - dy * u.x).abs();
                let along_par = dx * u.x + dy * u.y;
                if par_err <= dir_tol && along_par.abs() >= 0.2 {
                    return (
                        snap_round_dir_point(prev, u, along_par),
                        Some(SketchSnapKind::Parallel),
                        Some(InferredSnapTarget::Parallel {
                            ref_segment: seg_idx,
                        }),
                    );
                }
            }
        }
    }

    // Coincident point-on-segment snap against projected or construction reference lines.
    let mut best_coinc: Option<(f64, cadio_model::Point2)> = None;
    for &(a, b) in ref_segments {
        if let Some((dist, proj)) = project_point_onto_segment_interior(raw, a, b)
            && dist <= dir_tol
            && best_coinc.is_none_or(|(best_d, _)| dist < best_d)
        {
            best_coinc = Some((dist, proj));
        }
    }
    if let Some((_, proj)) = best_coinc {
        return (
            proj,
            Some(SketchSnapKind::Coincident),
            Some(InferredSnapTarget::Coincident(proj)),
        );
    }

    (base_pt, base_kind, None)
}

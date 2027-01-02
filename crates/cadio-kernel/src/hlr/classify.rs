//! Visibility splitting, ray-surface occlusion, segment merging, deduplication, and 2D math.

use super::*;

pub(super) fn classify_candidate(
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_, '_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    match &candidate.curve {
        CandidateCurve::Polyline(points) => {
            for pair in points.windows(2) {
                classify_line_segment(
                    pair[0],
                    pair[1],
                    candidate,
                    face_index,
                    splitter_index,
                    basis,
                    tol_2d,
                    depth_eps,
                    out,
                );
            }
        }
        CandidateCurve::CoplanarCircle {
            center,
            radius,
            depth,
            start_angle,
            sweep,
            is_full,
        } => {
            classify_coplanar_circle(
                *center,
                *radius,
                *depth,
                *start_angle,
                *sweep,
                *is_full,
                candidate,
                face_index,
                splitter_index,
                tol_2d,
                depth_eps,
                out,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn classify_line_segment(
    p0: Point3,
    p1: Point3,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_, '_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let (q0, z0) = basis.project(p0);
    let (q1, z1) = basis.project(p1);
    let len_2d = dist_2d(q0, q1);
    if len_2d <= tol_2d {
        return;
    }
    let seg_min = [q0[0].min(q1[0]), q0[1].min(q1[1])];
    let seg_max = [q0[0].max(q1[0]), q0[1].max(q1[1])];
    let z_max = z0.max(z1);

    let mut params = vec![0.0_f64, 1.0_f64];
    let eps_t = (tol_2d / len_2d).min(1e-6);

    splitter_index.visit(
        seg_min,
        seg_max,
        z_max + depth_eps,
        tol_2d,
        |idx| match splitter_index.primitives[idx] {
            SplitPrimitive::Line {
                start,
                end,
                min_depth,
            } => {
                if min_depth > z_max + depth_eps {
                    return;
                }
                collect_segment_split_params(q0, q1, start, end, eps_t, tol_2d, &mut params);
            }
            SplitPrimitive::Arc {
                center,
                radius,
                depth,
                start_angle,
                sweep,
                is_full,
            } => {
                if depth > z_max + depth_eps {
                    return;
                }
                collect_segment_circle_split_params(
                    q0,
                    q1,
                    center,
                    radius,
                    start_angle,
                    sweep,
                    is_full,
                    eps_t,
                    tol_2d,
                    &mut params,
                );
            }
        },
    );

    params.sort_by(f64::total_cmp);
    params.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut intervals: Vec<(f64, f64, ProjectedEdgeKind)> = Vec::new();
    for pair in params.windows(2) {
        let (t0, t1) = (pair[0], pair[1]);
        if (t1 - t0) * len_2d <= tol_2d {
            continue;
        }
        let tm = 0.5 * (t0 + t1);
        let qm = [q0[0] + (q1[0] - q0[0]) * tm, q0[1] + (q1[1] - q0[1]) * tm];
        let zm = z0 + (z1 - z0) * tm;
        let hidden = is_point_occluded(qm, zm, candidate, face_index, depth_eps);
        let kind = if hidden {
            ProjectedEdgeKind::Hidden
        } else {
            candidate.base_kind
        };
        if let Some(last) = intervals.last_mut()
            && last.2 == kind
            && (last.1 - t0).abs() <= 1e-9
        {
            last.1 = t1;
        } else {
            intervals.push((t0, t1, kind));
        }
    }

    for (t0, t1, kind) in intervals {
        let start = [q0[0] + (q1[0] - q0[0]) * t0, q0[1] + (q1[1] - q0[1]) * t0];
        let end = [q0[0] + (q1[0] - q0[0]) * t1, q0[1] + (q1[1] - q0[1]) * t1];
        if dist_2d(start, end) <= tol_2d {
            continue;
        }
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Line { start, end },
            kind,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn classify_coplanar_circle(
    center: [f64; 2],
    radius: f64,
    depth: f64,
    start_angle: f64,
    sweep: f64,
    is_full: bool,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_, '_>,
    splitter_index: &SplitterIndex,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let c_min = [center[0] - radius, center[1] - radius];
    let c_max = [center[0] + radius, center[1] + radius];
    let mut params = vec![0.0_f64, 1.0_f64];

    splitter_index.visit(
        c_min,
        c_max,
        depth + depth_eps,
        tol_2d,
        |idx| match splitter_index.primitives[idx] {
            SplitPrimitive::Line {
                start,
                end,
                min_depth,
            } => {
                if min_depth > depth + depth_eps {
                    return;
                }
                collect_circle_segment_split_params(
                    center,
                    radius,
                    start_angle,
                    sweep,
                    start,
                    end,
                    tol_2d,
                    &mut params,
                );
            }
            SplitPrimitive::Arc {
                center: c1,
                radius: r1,
                depth: d1,
                start_angle: s1,
                sweep: sw1,
                is_full: full1,
            } => {
                if d1 > depth + depth_eps {
                    return;
                }
                collect_circle_circle_split_params(
                    center,
                    radius,
                    start_angle,
                    sweep,
                    c1,
                    r1,
                    s1,
                    sw1,
                    full1,
                    tol_2d,
                    &mut params,
                );
            }
        },
    );

    params.sort_by(f64::total_cmp);
    params.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let mut intervals: Vec<(f64, f64, ProjectedEdgeKind)> = Vec::new();
    for pair in params.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        if (s1 - s0) * sweep.abs() * radius <= tol_2d {
            continue;
        }
        let sm = 0.5 * (s0 + s1);
        let theta = start_angle + sweep * sm;
        let qm = [
            center[0] + radius * theta.cos(),
            center[1] + radius * theta.sin(),
        ];
        let hidden = is_point_occluded(qm, depth, candidate, face_index, depth_eps);
        let kind = if hidden {
            ProjectedEdgeKind::Hidden
        } else {
            candidate.base_kind
        };
        if let Some(last) = intervals.last_mut()
            && last.2 == kind
            && (last.1 - s0).abs() <= 1e-9
        {
            last.1 = s1;
        } else {
            intervals.push((s0, s1, kind));
        }
    }

    // Wrap-around merge for a full circle when start and end intervals share the same visibility.
    if is_full
        && intervals.len() > 1
        && intervals.first().map(|x| x.2) == intervals.last().map(|x| x.2)
        && let Some(last) = intervals.pop()
    {
        intervals[0].0 = last.0 - 1.0;
    }

    if is_full && intervals.len() == 1 && (intervals[0].1 - intervals[0].0 - 1.0).abs() <= 1e-6 {
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Circle { center, radius },
            kind: intervals[0].2,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
        return;
    }

    let ccw = sweep >= 0.0;
    for (s0, s1, kind) in intervals {
        let a0 = normalize_angle(start_angle + sweep * s0);
        let a1 = normalize_angle(start_angle + sweep * s1);
        out.push(ProjectedSegment {
            curve: ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle: a0,
                end_angle: a1,
                ccw,
            },
            kind,
            source_body: candidate.source_body.clone(),
            source_edge: candidate.source_edge.clone(),
        });
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_segment_circle_split_params(
    q0: [f64; 2],
    q1: [f64; 2],
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    sweep: f64,
    is_full: bool,
    eps_t: f64,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let d = sub_2d(q1, q0);
    let f = sub_2d(q0, center);
    let aa = dot_2d(d, d);
    if aa <= tol_2d * tol_2d {
        return;
    }
    let bb = 2.0 * dot_2d(f, d);
    let cc = dot_2d(f, f) - radius * radius;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < -1e-9 * aa * radius * radius {
        return;
    }
    let sqrt_d = disc.max(0.0).sqrt();
    for sign in [-1.0, 1.0] {
        let t = (-bb + sign * sqrt_d) / (2.0 * aa);
        if t > eps_t && t < 1.0 - eps_t {
            if is_full {
                params.push(t);
            } else {
                let pt = [q0[0] + d[0] * t, q0[1] + d[1] * t];
                let angle = (pt[1] - center[1]).atan2(pt[0] - center[0]);
                if arc_parameter(angle, start_angle, sweep).is_some() {
                    params.push(t);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_circle_circle_split_params(
    c0: [f64; 2],
    r0: f64,
    start0: f64,
    sweep0: f64,
    c1: [f64; 2],
    r1: f64,
    start1: f64,
    sweep1: f64,
    is_full1: bool,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let dx = c1[0] - c0[0];
    let dy = c1[1] - c0[1];
    let d = dx.hypot(dy);
    if d <= tol_2d || d > r0 + r1 + tol_2d || d < (r0 - r1).abs() - tol_2d {
        return;
    }
    let a = (r0 * r0 - r1 * r1 + d * d) / (2.0 * d);
    let h2 = r0 * r0 - a * a;
    if h2 < -tol_2d * (r0 + r1) {
        return;
    }
    let h = h2.max(0.0).sqrt();
    let ux = dx / d;
    let uy = dy / d;
    let px = c0[0] + a * ux;
    let py = c0[1] + a * uy;
    for sign in [-1.0, 1.0] {
        let pt = [px + sign * h * (-uy), py + sign * h * ux];
        let ang0 = (pt[1] - c0[1]).atan2(pt[0] - c0[0]);
        if let Some(s) = arc_parameter(ang0, start0, sweep0)
            && s > 1e-7
            && s < 1.0 - 1e-7
        {
            if is_full1 {
                params.push(s);
            } else {
                let ang1 = (pt[1] - c1[1]).atan2(pt[0] - c1[0]);
                if arc_parameter(ang1, start1, sweep1).is_some() {
                    params.push(s);
                }
            }
        }
    }
}

pub(super) fn collect_segment_split_params(
    q0: [f64; 2],
    q1: [f64; 2],
    a: [f64; 2],
    b: [f64; 2],
    eps_t: f64,
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let r = sub_2d(q1, q0);
    let s = sub_2d(b, a);
    let r_len2 = dot_2d(r, r);
    let s_len2 = dot_2d(s, s);
    if r_len2 <= tol_2d * tol_2d || s_len2 <= tol_2d * tol_2d {
        return;
    }
    let denom = cross_2d(r, s);
    let qp = sub_2d(a, q0);
    let scale = (r_len2 * s_len2).sqrt();
    if denom.abs() <= 1e-12 * scale {
        // Collinear check: project triangle edge endpoints onto q0->q1 if close to the line.
        let perp_dist = cross_2d(qp, r).abs() / r_len2.sqrt();
        if perp_dist <= tol_2d {
            for p in [a, b] {
                let t = dot_2d(sub_2d(p, q0), r) / r_len2;
                if t > eps_t && t < 1.0 - eps_t {
                    params.push(t);
                }
            }
        }
        return;
    }
    let t = cross_2d(qp, s) / denom;
    let u = cross_2d(qp, r) / denom;
    let eps_u = (tol_2d / s_len2.sqrt()).min(1e-5);
    if t > eps_t && t < 1.0 - eps_t && u >= -eps_u && u <= 1.0 + eps_u {
        params.push(t);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn collect_circle_segment_split_params(
    center: [f64; 2],
    radius: f64,
    start_angle: f64,
    sweep: f64,
    a: [f64; 2],
    b: [f64; 2],
    tol_2d: f64,
    params: &mut Vec<f64>,
) {
    let d = sub_2d(b, a);
    let f = sub_2d(a, center);
    let aa = dot_2d(d, d);
    if aa <= tol_2d * tol_2d {
        return;
    }
    let bb = 2.0 * dot_2d(f, d);
    let cc = dot_2d(f, f) - radius * radius;
    let disc = bb * bb - 4.0 * aa * cc;
    if disc < -1e-9 * aa * radius * radius {
        return;
    }
    let sqrt_d = disc.max(0.0).sqrt();
    let eps_u = (tol_2d / aa.sqrt()).min(1e-5);
    for sign in [-1.0, 1.0] {
        let u = (-bb + sign * sqrt_d) / (2.0 * aa);
        if u >= -eps_u && u <= 1.0 + eps_u {
            let uc = u.clamp(0.0, 1.0);
            let pt = [a[0] + d[0] * uc, a[1] + d[1] * uc];
            let angle = (pt[1] - center[1]).atan2(pt[0] - center[0]);
            if let Some(s) = arc_parameter(angle, start_angle, sweep)
                && s > 1e-7
                && s < 1.0 - 1e-7
            {
                params.push(s);
            }
        }
    }
}

pub(super) fn arc_parameter(angle: f64, start_angle: f64, sweep: f64) -> Option<f64> {
    if sweep.abs() <= 1e-12 {
        return None;
    }
    let delta = if sweep > 0.0 {
        (angle - start_angle).rem_euclid(TAU)
    } else {
        (start_angle - angle).rem_euclid(TAU)
    };
    let abs_sweep = sweep.abs();
    if delta <= abs_sweep + 1e-7 {
        Some((delta / abs_sweep).clamp(0.0, 1.0))
    } else {
        None
    }
}

pub(super) fn should_skip_face(
    body_index: usize,
    face_id: EntityId,
    is_planar: bool,
    candidate: &CandidateEdge,
) -> bool {
    if body_index != candidate.body_index || !candidate.adjacent_faces.contains(&face_id) {
        return false;
    }
    // Planar adjacent faces cannot self-occlude their own boundary edge, and analytic
    // silhouettes never self-occlude against their own generating surface.
    is_planar || candidate.base_kind == ProjectedEdgeKind::Silhouette
}

pub(super) fn is_point_occluded(
    q: [f64; 2],
    z: f64,
    candidate: &CandidateEdge,
    face_index: &FaceOccluderIndex<'_, '_>,
    depth_eps: f64,
) -> bool {
    let ray_origin =
        Point3::new(0.0, 0.0, 0.0) + face_index.basis.right * q[0] + face_index.basis.up * q[1];
    let ray_dir = face_index.basis.forward;

    for cap in &face_index.cut_caps {
        if should_skip_face(cap.body_index, cap.face_id, true, candidate) {
            continue;
        }
        if cap.min_depth >= z - depth_eps {
            continue;
        }
        if q[0] < cap.min_2d[0] - face_index.tol_2d
            || q[0] > cap.max_2d[0] + face_index.tol_2d
            || q[1] < cap.min_2d[1] - face_index.tol_2d
            || q[1] > cap.max_2d[1] + face_index.tol_2d
        {
            continue;
        }
        if let Some((sec_origin, sec_normal, _)) = face_index.section {
            let denom = sec_normal.dot(ray_dir);
            if denom.abs() > 1e-12 {
                let t_hit = (sec_origin - ray_origin).dot(sec_normal) / denom;
                if t_hit < z - depth_eps && point_in_loops_2d(q, &cap.loops_2d) {
                    return true;
                }
            }
        }
    }

    let max_z = z - depth_eps;
    if max_z < face_index.min_ray_z {
        return false;
    }
    let query_box = Aabb3::new(
        Point3::new(
            q[0] - face_index.tol_2d,
            q[1] - face_index.tol_2d,
            face_index.min_ray_z,
        ),
        Point3::new(q[0] + face_index.tol_2d, q[1] + face_index.tol_2d, max_z),
    );
    let mut occluded = false;
    face_index.face_bvh.visit_aabb(query_box, |idx| {
        let occ = &face_index.faces[idx];
        if occ.min_depth >= z - depth_eps {
            return true;
        }
        if should_skip_face(occ.body_index, occ.face.id, occ.is_planar, candidate) {
            return true;
        }
        if ray_hits_occluding_face(
            occ, candidate, ray_origin, ray_dir, z, depth_eps, face_index,
        ) {
            occluded = true;
            return false;
        }
        true
    });
    occluded
}

pub(super) fn ray_hits_occluding_face(
    occ: &OccludingFace<'_, '_>,
    candidate: &CandidateEdge,
    ray_origin: Point3,
    ray_dir: Vector3,
    z_cand: f64,
    depth_eps: f64,
    face_index: &FaceOccluderIndex<'_, '_>,
) -> bool {
    let within_section = |p: Point3| -> bool {
        match face_index.section {
            Some((sec_origin, sec_normal, plane_eps)) => {
                (p - sec_origin).dot(sec_normal) <= plane_eps
            }
            None => true,
        }
    };
    let adj_curved = !occ.is_planar
        && occ.body_index == candidate.body_index
        && candidate.adjacent_faces.contains(&occ.face.id);
    let margin = if adj_curved {
        depth_eps.max(face_index.scene_scale * 5e-4)
    } else {
        depth_eps
    };

    let valid_domain = occ.face.domain.filter(|d| {
        d.u0.is_finite()
            && d.u1.is_finite()
            && d.v0.is_finite()
            && d.v1.is_finite()
            && d.u1 > d.u0
            && d.v1 > d.v0
    });
    let check_analytic_t = |t: f64| -> bool {
        if !t.is_finite() || t >= z_cand - margin {
            return false;
        }
        let p = ray_origin + ray_dir * t;
        if !within_section(p) {
            return false;
        }
        let Some((u, v)) = occ.surface.invert(p, valid_domain, face_index.inv_tol) else {
            return false;
        };
        if adj_curved && occ.surface.eval(u, v).normal.dot(ray_dir).abs() <= 0.1 {
            return false;
        }
        occ.contains_uv((u, v))
    };

    match occ.surface {
        SurfaceDef::Plane { origin, normal } => {
            let denom = normal.dot(ray_dir);
            if denom.abs() <= 1e-12 {
                return false;
            }
            let t = (*origin - ray_origin).dot(*normal) / denom;
            check_analytic_t(t)
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let Some(a) = axis.normalized() else {
                return false;
            };
            let oc = ray_origin - *origin;
            let dp = oc - a * oc.dot(a);
            let dd = ray_dir - a * ray_dir.dot(a);
            let aa = dd.dot(dd);
            if aa <= 1e-18 {
                return false;
            }
            let bb = 2.0 * dp.dot(dd);
            let cc = dp.dot(dp) - radius * radius;
            let disc = bb * bb - 4.0 * aa * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t((-bb - sq) / (2.0 * aa)) || check_analytic_t((-bb + sq) / (2.0 * aa))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let oc = ray_origin - *centre;
            let bb = 2.0 * oc.dot(ray_dir);
            let cc = oc.dot(oc) - radius * radius;
            let disc = bb * bb - 4.0 * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t(0.5 * (-bb - sq)) || check_analytic_t(0.5 * (-bb + sq))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let Some(a) = axis.normalized() else {
                return false;
            };
            let k2 = slope * slope;
            let oc = ray_origin - *apex;
            let da = ray_dir.dot(a);
            let oa = oc.dot(a);
            let d_perp = ray_dir - a * da;
            let o_perp = oc - a * oa;
            let aa = d_perp.dot(d_perp) - k2 * da * da;
            let bb = 2.0 * (o_perp.dot(d_perp) - k2 * oa * da);
            let cc = o_perp.dot(o_perp) - k2 * oa * oa;
            if aa.abs() <= 1e-14 {
                if bb.abs() <= 1e-14 {
                    return false;
                }
                return check_analytic_t(-cc / bb);
            }
            let disc = bb * bb - 4.0 * aa * cc;
            if disc < 0.0 {
                return false;
            }
            let sq = disc.sqrt();
            check_analytic_t((-bb - sq) / (2.0 * aa)) || check_analytic_t((-bb + sq) / (2.0 * aa))
        }
        SurfaceDef::Torus { .. }
        | SurfaceDef::Revolution { .. }
        | SurfaceDef::Extrusion { .. }
        | SurfaceDef::Offset { .. }
        | SurfaceDef::Nurbs(_) => {
            let ray_origin_far = ray_origin + ray_dir * face_index.min_ray_z;
            let graze_eps = depth_eps.max(face_index.scene_scale * 1e-5);
            let max_t = z_cand - face_index.min_ray_z - margin.min(graze_eps);
            if max_t <= 0.0 {
                return false;
            }
            occ.ray_face().is_some_and(|prepared| {
                prepared.any_hit_before(ray_origin_far, ray_dir, max_t, |hit| {
                    if adj_curved && hit.grazing {
                        return false;
                    }
                    let z_hit = face_index.min_ray_z + hit.t;
                    let req_margin = if hit.grazing { graze_eps } else { margin };
                    z_hit < z_cand - req_margin && within_section(hit.point)
                })
            })
        }
    }
}

pub(super) fn point_in_loops_2d(q: [f64; 2], loops: &[Vec<[f64; 2]>]) -> bool {
    let mut inside = false;
    for lp in loops {
        let n = lp.len();
        if n < 3 {
            continue;
        }
        let mut j = n - 1;
        for i in 0..n {
            let pi = lp[i];
            let pj = lp[j];
            let crosses = (pi[1] > q[1]) != (pj[1] > q[1]);
            if crosses {
                let x_int = (pj[0] - pi[0]) * (q[1] - pi[1]) / (pj[1] - pi[1]) + pi[0];
                if q[0] < x_int {
                    inside = !inside;
                }
            }
            j = i;
        }
    }
    inside
}

pub(super) fn merge_adjacent_segments(
    segments: Vec<ProjectedSegment>,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<ProjectedSegment> {
    let mut out: Vec<ProjectedSegment> = Vec::with_capacity(segments.len());
    for seg in segments {
        if let Some(prev) = out.last_mut()
            && try_merge_pair(prev, &seg, tol_2d, ang_tol)
        {
            continue;
        }
        out.push(seg);
    }
    out
}

pub(super) fn try_merge_pair(
    prev: &mut ProjectedSegment,
    next: &ProjectedSegment,
    tol_2d: f64,
    ang_tol: f64,
) -> bool {
    if prev.kind != next.kind
        || prev.source_body != next.source_body
        || prev.source_edge != next.source_edge
    {
        return false;
    }
    match (&mut prev.curve, &next.curve) {
        (ProjectedCurve2D::Line { start, end }, ProjectedCurve2D::Line { start: ns, end: ne }) => {
            if dist_2d(*end, *ns) > tol_2d {
                return false;
            }
            let d1 = sub_2d(*end, *start);
            let d2 = sub_2d(*ne, *ns);
            let l1 = norm_2d(d1);
            let l2 = norm_2d(d2);
            if l1 <= tol_2d || l2 <= tol_2d {
                return false;
            }
            let cos = dot_2d(d1, d2) / (l1 * l2);
            if cos >= 1.0 - ang_tol.max(1e-6) {
                *end = *ne;
                return true;
            }
            false
        }
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: ccw1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: ccw2,
            },
        ) => {
            if dist_2d(*c1, *c2) > tol_2d || (*r1 - *r2).abs() > tol_2d || *ccw1 != *ccw2 {
                return false;
            }
            if angle_diff(*e1, *s2) > 1e-6 {
                return false;
            }
            let total = arc_sweep(*s1, *e1, *ccw1) + arc_sweep(*s2, *e2, *ccw2);
            if (total - TAU).abs() <= 1e-5 {
                prev.curve = ProjectedCurve2D::Circle {
                    center: *c1,
                    radius: *r1,
                };
            } else {
                *e1 = *e2;
            }
            true
        }
        _ => false,
    }
}

pub(super) fn deduplicate_segments(
    segments: Vec<ProjectedSegment>,
    tol_2d: f64,
    ang_tol: f64,
) -> Vec<ProjectedSegment> {
    // Process higher-priority segments first (Visible > Silhouette > Hidden > Centerline > Hatch),
    // then longer segments first within the same priority, so subsumption is exact and deterministic.
    let mut ordered = segments;
    ordered.sort_by(|a, b| {
        b.kind
            .priority()
            .cmp(&a.kind.priority())
            .then_with(|| curve_measure(&b.curve).total_cmp(&curve_measure(&a.curve)))
            .then_with(|| b.source_edge.is_some().cmp(&a.source_edge.is_some()))
            .then_with(|| a.source_body.cmp(&b.source_body))
            .then_with(|| a.source_edge.cmp(&b.source_edge))
    });

    if ordered.len() <= 32 {
        let mut kept: Vec<ProjectedSegment> = Vec::with_capacity(ordered.len());
        for seg in ordered {
            let covered = kept
                .iter()
                .any(|existing| segment_subsumes(existing, &seg, tol_2d, ang_tol));
            if !covered {
                kept.push(seg);
            }
        }
        return kept;
    }

    // Build a 2D BVH over expanded segment bounds so each candidate checks only spatially
    // overlapping earlier kept segments (O(N log N) instead of O(N^2)), with bit-identical results.
    let seg_aabb = |curve: &ProjectedCurve2D| -> Aabb3 {
        match *curve {
            ProjectedCurve2D::Line { start, end } => {
                let pad = tol_2d * 2.0;
                Aabb3::new(
                    Point3::new(start[0].min(end[0]) - pad, start[1].min(end[1]) - pad, 0.0),
                    Point3::new(start[0].max(end[0]) + pad, start[1].max(end[1]) + pad, 0.0),
                )
            }
            ProjectedCurve2D::Circle { center, radius }
            | ProjectedCurve2D::Arc { center, radius, .. } => {
                let pad = (tol_2d * 4.0).max(radius * 1e-3) + tol_2d;
                let r = radius + pad;
                Aabb3::new(
                    Point3::new(center[0] - r, center[1] - r, 0.0),
                    Point3::new(center[0] + r, center[1] + r, 0.0),
                )
            }
        }
    };
    let boxes: Vec<Aabb3> = ordered.iter().map(|s| seg_aabb(&s.curve)).collect();
    let items: Vec<(usize, Aabb3)> = boxes.iter().copied().enumerate().collect();
    let bvh = Bvh::build(&items);

    let mut is_kept = vec![false; ordered.len()];
    for i in 0..ordered.len() {
        let mut covered = false;
        bvh.visit_aabb(boxes[i], |j| {
            if j < i && is_kept[j] && segment_subsumes(&ordered[j], &ordered[i], tol_2d, ang_tol) {
                covered = true;
                return false;
            }
            true
        });
        if !covered {
            is_kept[i] = true;
        }
    }
    ordered
        .into_iter()
        .zip(is_kept)
        .filter_map(|(seg, keep)| keep.then_some(seg))
        .collect()
}

pub(super) fn curve_measure(curve: &ProjectedCurve2D) -> f64 {
    match *curve {
        ProjectedCurve2D::Line { start, end } => dist_2d(start, end),
        ProjectedCurve2D::Circle { radius, .. } => TAU * radius,
        ProjectedCurve2D::Arc {
            radius,
            start_angle,
            end_angle,
            ccw,
            ..
        } => radius * arc_sweep(start_angle, end_angle, ccw),
    }
}

pub(super) fn segment_subsumes(
    existing: &ProjectedSegment,
    candidate: &ProjectedSegment,
    tol_2d: f64,
    ang_tol: f64,
) -> bool {
    if (existing.kind == ProjectedEdgeKind::Centerline
        || candidate.kind == ProjectedEdgeKind::Centerline)
        && existing.kind != candidate.kind
    {
        return false;
    }
    if existing.kind == ProjectedEdgeKind::Hidden && candidate.kind == ProjectedEdgeKind::Hatch {
        return false;
    }
    match (&existing.curve, &candidate.curve) {
        (
            ProjectedCurve2D::Line { start: a0, end: a1 },
            ProjectedCurve2D::Line { start: b0, end: b1 },
        ) => {
            let (ea0, ea1) = canonical_line(*a0, *a1);
            let (eb0, eb1) = canonical_line(*b0, *b1);
            if dist_2d(ea0, eb0) <= tol_2d && dist_2d(ea1, eb1) <= tol_2d {
                return existing.kind.priority() >= candidate.kind.priority();
            }
            // Collinear containment check for subsumed hidden segments or same-body collinear lines.
            let allow_subsegment = existing.kind.priority() > candidate.kind.priority()
                || (existing.kind == candidate.kind
                    && existing.source_body == candidate.source_body);
            if !allow_subsegment {
                return false;
            }
            line_contains_line(*a0, *a1, *b0, *b1, tol_2d)
        }
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Circle {
                center: c2,
                radius: r2,
            },
        ) => {
            dist_2d(*c1, *c2) <= tol_2d
                && (*r1 - *r2).abs() <= tol_2d
                && existing.kind.priority() >= candidate.kind.priority()
        }
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                ..
            },
        ) => {
            dist_2d(*c1, *c2) <= tol_2d
                && (*r1 - *r2).abs() <= tol_2d
                && (existing.kind.priority() > candidate.kind.priority()
                    || (existing.kind == candidate.kind
                        && existing.source_body == candidate.source_body))
        }
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: ccw1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: ccw2,
            },
        ) => {
            let _ = ang_tol;
            if dist_2d(*c1, *c2) > tol_2d || (*r1 - *r2).abs() > tol_2d {
                return false;
            }
            let same_arc = (*ccw1 == *ccw2
                && angle_diff(*s1, *s2) <= 1e-6
                && angle_diff(*e1, *e2) <= 1e-6)
                || (*ccw1 != *ccw2 && angle_diff(*s1, *e2) <= 1e-6 && angle_diff(*e1, *s2) <= 1e-6);
            same_arc && existing.kind.priority() >= candidate.kind.priority()
        }
        (ProjectedCurve2D::Circle { center, radius }, ProjectedCurve2D::Line { start, end })
            if candidate.kind == ProjectedEdgeKind::Silhouette
                && existing.kind.priority() > candidate.kind.priority() =>
        {
            let chord_tol = (tol_2d * 4.0).max(*radius * 1e-3);
            let len = dist_2d(*start, *end);
            let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
            let mid_r = (*radius * *radius - 0.25 * len * len).max(0.0).sqrt();
            len <= 0.5 * *radius
                && (dist_2d(*start, *center) - *radius).abs() <= chord_tol
                && (dist_2d(mid, *center) - mid_r).abs() <= chord_tol
                && (dist_2d(*end, *center) - *radius).abs() <= chord_tol
        }
        (
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            },
            ProjectedCurve2D::Line { start, end },
        ) if candidate.kind == ProjectedEdgeKind::Silhouette
            && existing.kind.priority() > candidate.kind.priority() =>
        {
            let chord_tol = (tol_2d * 4.0).max(*radius * 1e-3);
            let len = dist_2d(*start, *end);
            let mid = [0.5 * (start[0] + end[0]), 0.5 * (start[1] + end[1])];
            let mid_r = (*radius * *radius - 0.25 * len * len).max(0.0).sqrt();
            let mid_angle = (mid[1] - center[1]).atan2(mid[0] - center[0]);
            len <= 0.5 * *radius
                && (dist_2d(*start, *center) - *radius).abs() <= chord_tol
                && (dist_2d(mid, *center) - mid_r).abs() <= chord_tol
                && (dist_2d(*end, *center) - *radius).abs() <= chord_tol
                && angle_in_arc(mid_angle, *start_angle, *end_angle, *ccw)
        }
        _ => false,
    }
}

pub(super) fn line_contains_line(
    a0: [f64; 2],
    a1: [f64; 2],
    b0: [f64; 2],
    b1: [f64; 2],
    tol_2d: f64,
) -> bool {
    let dir = sub_2d(a1, a0);
    let len2 = dot_2d(dir, dir);
    if len2 <= tol_2d * tol_2d {
        return false;
    }
    let len = len2.sqrt();
    for p in [b0, b1] {
        let offset = sub_2d(p, a0);
        let perp = cross_2d(offset, dir).abs() / len;
        if perp > tol_2d {
            return false;
        }
        let t = dot_2d(offset, dir) / len2;
        let eps = tol_2d / len;
        if t < -eps || t > 1.0 + eps {
            return false;
        }
    }
    true
}

pub(super) fn sort_segments_canonically(segments: &mut [ProjectedSegment]) {
    segments.sort_by(compare_segments);
}

pub(super) fn compare_segments(a: &ProjectedSegment, b: &ProjectedSegment) -> Ordering {
    a.kind
        .sort_rank()
        .cmp(&b.kind.sort_rank())
        .then_with(|| a.source_body.cmp(&b.source_body))
        .then_with(|| a.source_edge.cmp(&b.source_edge))
        .then_with(|| compare_curves(&a.curve, &b.curve))
}

pub(super) fn compare_curves(a: &ProjectedCurve2D, b: &ProjectedCurve2D) -> Ordering {
    let rank = |c: &ProjectedCurve2D| match c {
        ProjectedCurve2D::Line { .. } => 0u8,
        ProjectedCurve2D::Arc { .. } => 1u8,
        ProjectedCurve2D::Circle { .. } => 2u8,
    };
    rank(a).cmp(&rank(b)).then_with(|| match (a, b) {
        (
            ProjectedCurve2D::Line { start: s1, end: e1 },
            ProjectedCurve2D::Line { start: s2, end: e2 },
        ) => s1[0]
            .total_cmp(&s2[0])
            .then_with(|| s1[1].total_cmp(&s2[1]))
            .then_with(|| e1[0].total_cmp(&e2[0]))
            .then_with(|| e1[1].total_cmp(&e2[1])),
        (
            ProjectedCurve2D::Arc {
                center: c1,
                radius: r1,
                start_angle: s1,
                end_angle: e1,
                ccw: w1,
            },
            ProjectedCurve2D::Arc {
                center: c2,
                radius: r2,
                start_angle: s2,
                end_angle: e2,
                ccw: w2,
            },
        ) => c1[0]
            .total_cmp(&c2[0])
            .then_with(|| c1[1].total_cmp(&c2[1]))
            .then_with(|| r1.total_cmp(r2))
            .then_with(|| s1.total_cmp(s2))
            .then_with(|| e1.total_cmp(e2))
            .then_with(|| w1.cmp(w2)),
        (
            ProjectedCurve2D::Circle {
                center: c1,
                radius: r1,
            },
            ProjectedCurve2D::Circle {
                center: c2,
                radius: r2,
            },
        ) => c1[0]
            .total_cmp(&c2[0])
            .then_with(|| c1[1].total_cmp(&c2[1]))
            .then_with(|| r1.total_cmp(r2)),
        _ => Ordering::Equal,
    })
}

pub(super) fn compute_bounds(segments: &[ProjectedSegment]) -> ([f64; 2], [f64; 2]) {
    if segments.is_empty() {
        return ([0.0, 0.0], [0.0, 0.0]);
    }
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    let mut include = |p: [f64; 2]| {
        min[0] = min[0].min(p[0]);
        min[1] = min[1].min(p[1]);
        max[0] = max[0].max(p[0]);
        max[1] = max[1].max(p[1]);
    };

    for seg in segments {
        match seg.curve {
            ProjectedCurve2D::Line { start, end } => {
                include(start);
                include(end);
            }
            ProjectedCurve2D::Circle { center, radius } => {
                include([center[0] - radius, center[1] - radius]);
                include([center[0] + radius, center[1] + radius]);
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            } => {
                include([
                    center[0] + radius * start_angle.cos(),
                    center[1] + radius * start_angle.sin(),
                ]);
                include([
                    center[0] + radius * end_angle.cos(),
                    center[1] + radius * end_angle.sin(),
                ]);
                for cardinal in [0.0, FRAC_PI_2, PI, 3.0 * FRAC_PI_2] {
                    if angle_in_arc(cardinal, start_angle, end_angle, ccw) {
                        include([
                            center[0] + radius * cardinal.cos(),
                            center[1] + radius * cardinal.sin(),
                        ]);
                    }
                }
            }
        }
    }
    if !min[0].is_finite() {
        ([0.0, 0.0], [0.0, 0.0])
    } else {
        (min, max)
    }
}

pub(super) fn angle_in_arc(theta: f64, start: f64, end: f64, ccw: bool) -> bool {
    let sweep = arc_sweep(start, end, ccw);
    let offset = if ccw {
        (theta - start).rem_euclid(TAU)
    } else {
        (start - theta).rem_euclid(TAU)
    };
    offset <= sweep + 1e-12
}

pub(super) fn arc_sweep(start: f64, end: f64, ccw: bool) -> f64 {
    let raw = if ccw {
        (end - start).rem_euclid(TAU)
    } else {
        (start - end).rem_euclid(TAU)
    };
    if raw <= 1e-12 { TAU } else { raw }
}

pub(super) fn normalize_angle(a: f64) -> f64 {
    let r = a.rem_euclid(TAU);
    if (r - TAU).abs() <= 1e-12 { 0.0 } else { r }
}

pub(super) fn angle_diff(a: f64, b: f64) -> f64 {
    let d = (a - b).rem_euclid(TAU);
    d.min(TAU - d)
}

pub(super) fn canonical_line(a: [f64; 2], b: [f64; 2]) -> ([f64; 2], [f64; 2]) {
    let cmp = a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]));
    if cmp != Ordering::Greater {
        (a, b)
    } else {
        (b, a)
    }
}

pub(super) fn sub_2d(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

pub(super) fn dot_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

pub(super) fn cross_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

pub(super) fn norm_2d(a: [f64; 2]) -> f64 {
    dot_2d(a, a).sqrt()
}

pub(super) fn dist_2d(a: [f64; 2], b: [f64; 2]) -> f64 {
    norm_2d(sub_2d(a, b))
}

pub(super) fn compare_point3(a: Point3, b: Point3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then_with(|| a.y.total_cmp(&b.y))
        .then_with(|| a.z.total_cmp(&b.z))
}

pub(super) fn compare_point2(a: [f64; 2], b: [f64; 2]) -> Ordering {
    a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bvh_deduplicate_segments_matches_quadratic_reference() {
        let mut segments = Vec::new();
        for i in 0..60 {
            let x = (i % 15) as f64 * 10.0;
            let y = (i / 15) as f64 * 10.0;
            segments.push(ProjectedSegment {
                curve: ProjectedCurve2D::Line {
                    start: [x, y],
                    end: [x + 8.0, y],
                },
                kind: ProjectedEdgeKind::Visible,
                source_body: "b0".to_owned(),
                source_edge: Some(format!("e{i}")),
            });
            // Subsumed hidden subsegment on the same line.
            segments.push(ProjectedSegment {
                curve: ProjectedCurve2D::Line {
                    start: [x + 1.0, y],
                    end: [x + 6.0, y],
                },
                kind: ProjectedEdgeKind::Hidden,
                source_body: "b0".to_owned(),
                source_edge: Some(format!("h{i}")),
            });
            // Circle + subsumed arc and chord silhouette.
            segments.push(ProjectedSegment {
                curve: ProjectedCurve2D::Circle {
                    center: [x + 4.0, y + 4.0],
                    radius: 2.0,
                },
                kind: ProjectedEdgeKind::Visible,
                source_body: "b0".to_owned(),
                source_edge: Some(format!("c{i}")),
            });
            segments.push(ProjectedSegment {
                curve: ProjectedCurve2D::Arc {
                    center: [x + 4.0, y + 4.0],
                    radius: 2.0,
                    start_angle: 0.0,
                    end_angle: 1.0,
                    ccw: true,
                },
                kind: ProjectedEdgeKind::Hidden,
                source_body: "b0".to_owned(),
                source_edge: Some(format!("a{i}")),
            });
        }
        let tol_2d = 1e-4;
        let ang_tol = 1e-4;

        // Quadratic reference on the exact same pre-sorted order.
        let mut expected_in = segments.clone();
        expected_in.sort_by(|a, b| {
            b.kind
                .priority()
                .cmp(&a.kind.priority())
                .then_with(|| curve_measure(&b.curve).total_cmp(&curve_measure(&a.curve)))
                .then_with(|| b.source_edge.is_some().cmp(&a.source_edge.is_some()))
                .then_with(|| a.source_body.cmp(&b.source_body))
                .then_with(|| a.source_edge.cmp(&b.source_edge))
        });
        let mut reference: Vec<ProjectedSegment> = Vec::new();
        for seg in expected_in {
            if !reference
                .iter()
                .any(|existing| segment_subsumes(existing, &seg, tol_2d, ang_tol))
            {
                reference.push(seg);
            }
        }

        let got = deduplicate_segments(segments, tol_2d, ang_tol);
        assert_eq!(got.len(), reference.len());
        assert_eq!(got, reference);
    }
}

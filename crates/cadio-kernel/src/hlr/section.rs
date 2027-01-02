//! Planar section clipping, cut-loop chaining, circle fitting, and 45-degree hatching.

use super::*;

pub(super) fn plane_crossing(a: Point3, da: f64, b: Point3, db: f64) -> Point3 {
    let (p0, d0, p1, d1) = if compare_point3(a, b) != Ordering::Greater {
        (a, da, b, db)
    } else {
        (b, db, a, da)
    };
    let denom = d0 - d1;
    let t = if denom.abs() <= 1e-18 {
        0.5
    } else {
        (d0 / denom).clamp(0.0, 1.0)
    };
    Point3::new(
        p0.x + (p1.x - p0.x) * t,
        p0.y + (p1.y - p0.y) * t,
        p0.z + (p1.z - p0.z) * t,
    )
}

pub(super) fn clip_segment_to_section(
    p0: Point3,
    p1: Point3,
    sec_origin: Point3,
    sec_normal: Vector3,
    plane_eps: f64,
) -> Option<(Point3, Point3)> {
    let d0 = (p0 - sec_origin).dot(sec_normal);
    let d1 = (p1 - sec_origin).dot(sec_normal);
    if d0 > plane_eps && d1 > plane_eps {
        return None;
    }
    if d0 <= plane_eps && d1 <= plane_eps {
        return Some((p0, p1));
    }
    let cross = plane_crossing(p0, d0, p1, d1);
    if d0 <= plane_eps {
        Some((p0, cross))
    } else {
        Some((cross, p1))
    }
}

pub(super) fn clip_polyline_by_section(
    pts: Vec<Point3>,
    section: Option<(Point3, Vector3, f64)>,
) -> Vec<CandidateCurve> {
    if pts.len() < 2 {
        return Vec::new();
    }
    let Some((sec_origin, sec_normal, plane_eps)) = section else {
        return vec![CandidateCurve::Polyline(pts)];
    };
    let mut runs: Vec<Vec<Point3>> = Vec::new();
    let mut current: Vec<Point3> = Vec::new();
    for pair in pts.windows(2) {
        if let Some((a, b)) =
            clip_segment_to_section(pair[0], pair[1], sec_origin, sec_normal, plane_eps)
        {
            if current.last().is_some_and(|last| last.distance(a) <= 1e-9) {
                current.push(b);
            } else {
                if current.len() >= 2 {
                    runs.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                current.push(a);
                current.push(b);
            }
        } else if current.len() >= 2 {
            runs.push(std::mem::take(&mut current));
        } else {
            current.clear();
        }
    }
    if current.len() >= 2 {
        runs.push(current);
    }
    runs.into_iter().map(CandidateCurve::Polyline).collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn clip_circle_angles_to_section(
    centre: Point3,
    unit_n: Vector3,
    radius: f64,
    start: f64,
    span: f64,
    sec_origin: Point3,
    sec_normal: Vector3,
    plane_eps: f64,
) -> Vec<(f64, f64)> {
    let c0 = (centre - sec_origin).dot(sec_normal);
    let (cu, cv) = CurveDef::basis(unit_n);
    let a = radius * cu.dot(sec_normal);
    let b = radius * cv.dot(sec_normal);
    let amp = a.hypot(b);
    if amp <= 1e-12 * radius.max(1.0) {
        return if c0 <= plane_eps {
            vec![(start, span)]
        } else {
            Vec::new()
        };
    }
    let rhs = (-c0 + plane_eps) / amp;
    if rhs >= 1.0 - 1e-12 {
        return vec![(start, span)];
    }
    if rhs <= -1.0 + 1e-12 {
        return Vec::new();
    }

    let alpha = rhs.clamp(-1.0, 1.0).acos();
    let phi = b.atan2(a);
    let valid_lo = phi + alpha;
    let valid_hi = phi + TAU - alpha;

    let arc_lo = start.min(start + span);
    let arc_hi = start.max(start + span);
    let k_min = ((arc_lo - valid_hi) / TAU).floor() as i64 - 1;
    let k_max = ((arc_hi - valid_lo) / TAU).ceil() as i64 + 1;

    let mut pieces = Vec::new();
    for k in k_min..=k_max {
        let shift = (k as f64) * TAU;
        let lo = arc_lo.max(valid_lo + shift);
        let hi = arc_hi.min(valid_hi + shift);
        if hi - lo > 1e-9 {
            if span >= 0.0 {
                pieces.push((lo, hi - lo));
            } else {
                pieces.push((hi, -(hi - lo)));
            }
        }
    }
    pieces
}

pub(super) struct BodySectionResult {
    pub(super) has_geometry: bool,
    pub(super) cut_cap: Option<CutCapOccluder>,
    pub(super) cut_boundary_candidates: Vec<CandidateEdge>,
    pub(super) loops_2d: Vec<Vec<[f64; 2]>>,
}

#[derive(Clone, Copy)]
pub(super) enum PlaneSide {
    Below,
    On,
    Above,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn clip_body_for_section(
    body: &Body,
    body_index: usize,
    body_id: &str,
    sec_origin: Point3,
    sec_normal: Vector3,
    cut_u: Vector3,
    cut_v: Vector3,
    basis: &CameraBasis,
    tol: Tolerance,
    tol_2d: f64,
    ang_tol: f64,
    plane_eps: f64,
    area_eps: f64,
) -> BodySectionResult {
    let mut has_geometry = false;
    let mut cut_boundary_candidates = Vec::new();
    let mut loops_2d = Vec::new();

    let Ok(face_meshes) = tessellate_faces(body, tol) else {
        return BodySectionResult {
            has_geometry: false,
            cut_cap: None,
            cut_boundary_candidates,
            loops_2d,
        };
    };

    let existing_face_ids: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .map(|f| f.id)
        .collect();
    let cut_face_id = (1_u64..)
        .map(EntityId::new)
        .find(|id| !existing_face_ids.contains(id))
        .unwrap_or_else(|| EntityId::new(u64::MAX));

    let signed_dist = |p: Point3| (p - sec_origin).dot(sec_normal);
    let snap_on = |p: Point3| {
        let d = signed_dist(p);
        p + sec_normal * (-d)
    };
    let classify_side = |d: f64| {
        if d < -plane_eps {
            PlaneSide::Below
        } else if d > plane_eps {
            PlaneSide::Above
        } else {
            PlaneSide::On
        }
    };
    let to_cut_2d = |p: Point3| -> [f64; 2] {
        let delta = p - sec_origin;
        [delta.dot(cut_u), delta.dot(cut_v)]
    };
    let from_cut_2d = |uv: [f64; 2]| -> Point3 { sec_origin + cut_u * uv[0] + cut_v * uv[1] };

    let mut cut_half_edges: Vec<([f64; 2], [f64; 2])> = Vec::new();

    for (_face_id, triangles) in face_meshes {
        for tri in triangles {
            let clipped = clip_triangle_to_halfspace(
                tri,
                &signed_dist,
                &snap_on,
                &classify_side,
                sec_normal,
                area_eps,
            );
            for sub_tri in clipped {
                has_geometry = true;
                for (u, v) in [
                    (sub_tri.a, sub_tri.b),
                    (sub_tri.b, sub_tri.c),
                    (sub_tri.c, sub_tri.a),
                ] {
                    if signed_dist(u).abs() <= plane_eps && signed_dist(v).abs() <= plane_eps {
                        let u2 = to_cut_2d(u);
                        let v2 = to_cut_2d(v);
                        if dist_2d(u2, v2) > tol_2d {
                            // Reverse wall half-edge (u -> v) to (v -> u) for the outward (+n) cap.
                            cut_half_edges.push((v2, u2));
                        }
                    }
                }
            }
        }
    }

    let snap_tol = tol_2d.max(1e-7);
    let boundary_edges = cancel_opposite_half_edges(cut_half_edges, snap_tol);
    let raw_loops = chain_cut_loops(boundary_edges, snap_tol);

    let mut outer_loops: Vec<Vec<[f64; 2]>> = Vec::new();
    let mut hole_loops: Vec<Vec<[f64; 2]>> = Vec::new();

    for raw in raw_loops {
        let simplified = simplify_closed_polygon(raw, tol_2d * 0.25);
        if simplified.len() < 3 {
            continue;
        }
        let area = polygon_signed_area(&simplified);
        if area.abs() <= area_eps {
            continue;
        }

        let proj_loop: Vec<[f64; 2]> = simplified
            .iter()
            .map(|&uv| basis.project(from_cut_2d(uv)).0)
            .collect();
        loops_2d.push(proj_loop);

        let cut_faces_parallel = sec_normal.dot(basis.forward).abs() >= 1.0 - ang_tol.max(1e-6);
        if cut_faces_parallel && let Some((c_uv, r)) = fit_circle_loop(&simplified, tol_2d) {
            let c_3d = from_cut_2d(c_uv);
            let (c2, depth) = basis.project(c_3d);
            cut_boundary_candidates.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![cut_face_id],
                base_kind: ProjectedEdgeKind::Visible,
                curve: CandidateCurve::CoplanarCircle {
                    center: c2,
                    radius: r,
                    depth,
                    start_angle: 0.0,
                    sweep: TAU,
                    is_full: true,
                },
            });
        } else {
            let mut pts_3d: Vec<Point3> = simplified.iter().map(|&uv| from_cut_2d(uv)).collect();
            if let Some(&first) = pts_3d.first() {
                pts_3d.push(first);
            }
            cut_boundary_candidates.push(CandidateEdge {
                body_index,
                source_body: body_id.to_owned(),
                source_edge: None,
                adjacent_faces: vec![cut_face_id],
                base_kind: ProjectedEdgeKind::Visible,
                curve: CandidateCurve::Polyline(pts_3d),
            });
        }

        if area > 0.0 {
            outer_loops.push(simplified);
        } else {
            hole_loops.push(simplified);
        }
    }

    let cut_cap = if sec_normal.dot(basis.forward) < -1e-12 && !loops_2d.is_empty() {
        let mut min_2d = [f64::INFINITY; 2];
        let mut max_2d = [f64::NEG_INFINITY; 2];
        let mut min_depth = f64::INFINITY;
        for lp in &loops_2d {
            for &p in lp {
                min_2d[0] = min_2d[0].min(p[0]);
                min_2d[1] = min_2d[1].min(p[1]);
                max_2d[0] = max_2d[0].max(p[0]);
                max_2d[1] = max_2d[1].max(p[1]);
            }
        }
        for lp in outer_loops.iter().chain(hole_loops.iter()) {
            for &uv in lp {
                let (_, z) = basis.project(from_cut_2d(uv));
                min_depth = min_depth.min(z);
            }
        }
        Some(CutCapOccluder {
            body_index,
            face_id: cut_face_id,
            loops_2d: loops_2d.clone(),
            min_2d,
            max_2d,
            min_depth,
        })
    } else {
        None
    };

    BodySectionResult {
        has_geometry: has_geometry || cut_cap.is_some(),
        cut_cap,
        cut_boundary_candidates,
        loops_2d,
    }
}

pub(super) fn clip_triangle_to_halfspace(
    tri: Triangle,
    signed_dist: &impl Fn(Point3) -> f64,
    snap_on: &impl Fn(Point3) -> Point3,
    classify_side: &impl Fn(f64) -> PlaneSide,
    sec_normal: Vector3,
    area_eps: f64,
) -> Vec<Triangle> {
    let verts = [tri.a, tri.b, tri.c];
    let dists = [
        signed_dist(verts[0]),
        signed_dist(verts[1]),
        signed_dist(verts[2]),
    ];
    let sides = [
        classify_side(dists[0]),
        classify_side(dists[1]),
        classify_side(dists[2]),
    ];

    let below_count = sides
        .iter()
        .filter(|s| matches!(s, PlaneSide::Below))
        .count();
    let above_count = sides
        .iter()
        .filter(|s| matches!(s, PlaneSide::Above))
        .count();

    if below_count == 0 && above_count == 0 {
        let normal = (tri.b - tri.a).cross(tri.c - tri.a);
        if normal.dot(sec_normal) > 0.0 && normal.length() > area_eps {
            return vec![Triangle {
                a: snap_on(tri.a),
                b: snap_on(tri.b),
                c: snap_on(tri.c),
            }];
        }
        return Vec::new();
    }

    if above_count == 0 {
        let map_v = |i: usize| {
            if matches!(sides[i], PlaneSide::On) {
                snap_on(verts[i])
            } else {
                verts[i]
            }
        };
        return vec![Triangle {
            a: map_v(0),
            b: map_v(1),
            c: map_v(2),
        }];
    }

    if below_count == 0 {
        return Vec::new();
    }

    if below_count == 1
        && above_count == 1
        && let Some(b_idx) = sides.iter().position(|s| matches!(s, PlaneSide::Below))
    {
        let i1 = (b_idx + 1) % 3;
        let i2 = (b_idx + 2) % 3;
        if matches!(sides[i1], PlaneSide::On) {
            let x = plane_crossing(verts[b_idx], dists[b_idx], verts[i2], dists[i2]);
            return vec![Triangle {
                a: verts[b_idx],
                b: snap_on(verts[i1]),
                c: x,
            }];
        } else {
            let x = plane_crossing(verts[b_idx], dists[b_idx], verts[i1], dists[i1]);
            return vec![Triangle {
                a: verts[b_idx],
                b: x,
                c: snap_on(verts[i2]),
            }];
        }
    }

    if below_count == 1
        && above_count == 2
        && let Some(b_idx) = sides.iter().position(|s| matches!(s, PlaneSide::Below))
    {
        let i1 = (b_idx + 1) % 3;
        let i2 = (b_idx + 2) % 3;
        let x1 = plane_crossing(verts[b_idx], dists[b_idx], verts[i1], dists[i1]);
        let x2 = plane_crossing(verts[b_idx], dists[b_idx], verts[i2], dists[i2]);
        return vec![Triangle {
            a: verts[b_idx],
            b: x1,
            c: x2,
        }];
    }

    // Two Below, one Above.
    let Some(a_idx) = sides.iter().position(|s| matches!(s, PlaneSide::Above)) else {
        return Vec::new();
    };
    let i1 = (a_idx + 1) % 3;
    let i2 = (a_idx + 2) % 3;
    let x1 = plane_crossing(verts[a_idx], dists[a_idx], verts[i1], dists[i1]);
    let x2 = plane_crossing(verts[a_idx], dists[a_idx], verts[i2], dists[i2]);
    vec![
        Triangle {
            a: verts[i1],
            b: verts[i2],
            c: x2,
        },
        Triangle {
            a: verts[i1],
            b: x2,
            c: x1,
        },
    ]
}

pub(super) fn cancel_opposite_half_edges(
    mut edges: Vec<([f64; 2], [f64; 2])>,
    snap_tol: f64,
) -> Vec<([f64; 2], [f64; 2])> {
    let min_x = |e: &([f64; 2], [f64; 2])| e.0[0].min(e.1[0]);
    edges.sort_by(|a, b| {
        min_x(a)
            .total_cmp(&min_x(b))
            .then_with(|| compare_point2(a.0, b.0))
            .then_with(|| compare_point2(a.1, b.1))
    });

    let mut cancelled = vec![false; edges.len()];
    for i in 0..edges.len() {
        if cancelled[i] {
            continue;
        }
        let (p0, p1) = edges[i];
        let limit_x = min_x(&edges[i]) + snap_tol;
        for j in (i + 1)..edges.len() {
            if min_x(&edges[j]) > limit_x {
                break;
            }
            if cancelled[j] {
                continue;
            }
            let (q0, q1) = edges[j];
            if dist_2d(p0, q1) <= snap_tol && dist_2d(p1, q0) <= snap_tol {
                cancelled[i] = true;
                cancelled[j] = true;
                break;
            }
        }
    }

    edges
        .into_iter()
        .enumerate()
        .filter_map(|(idx, edge)| if cancelled[idx] { None } else { Some(edge) })
        .collect()
}

pub(super) fn chain_cut_loops(
    mut edges: Vec<([f64; 2], [f64; 2])>,
    snap_tol: f64,
) -> Vec<Vec<[f64; 2]>> {
    edges.sort_by(|a, b| compare_point2(a.0, b.0).then_with(|| compare_point2(a.1, b.1)));
    let mut visited = vec![false; edges.len()];
    let mut loops = Vec::new();

    for start_idx in 0..edges.len() {
        if visited[start_idx] {
            continue;
        }
        visited[start_idx] = true;
        let origin = edges[start_idx].0;
        let mut curr = edges[start_idx].1;
        let mut pts = vec![origin, curr];

        loop {
            if pts.len() >= 4 && dist_2d(curr, origin) <= snap_tol {
                pts.pop();
                loops.push(pts);
                break;
            }
            let mut best: Option<(usize, f64)> = None;
            for (j, &(s, _)) in edges.iter().enumerate() {
                if visited[j] {
                    continue;
                }
                let d = dist_2d(curr, s);
                if d <= snap_tol && best.is_none_or(|(_, bd)| d < bd) {
                    best = Some((j, d));
                }
            }
            let Some((next_idx, _)) = best else {
                break;
            };
            visited[next_idx] = true;
            curr = edges[next_idx].1;
            pts.push(curr);
        }
    }
    loops
}

pub(super) fn simplify_closed_polygon(mut pts: Vec<[f64; 2]>, eps: f64) -> Vec<[f64; 2]> {
    if pts.len() < 3 {
        return pts;
    }
    let mut changed = true;
    while changed && pts.len() >= 3 {
        changed = false;
        let n = pts.len();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            let prev = pts[(i + n - 1) % n];
            let curr = pts[i];
            let next = pts[(i + 1) % n];
            let seg = sub_2d(next, prev);
            let len = norm_2d(seg);
            if len <= eps {
                changed = true;
                continue;
            }
            let offset = sub_2d(curr, prev);
            let perp = cross_2d(offset, seg).abs() / len;
            let along = dot_2d(offset, seg) / (len * len);
            if perp <= eps && (-1e-6..=1.0 + 1e-6).contains(&along) {
                changed = true;
                continue;
            }
            out.push(curr);
        }
        pts = out;
    }
    pts
}

pub(super) fn polygon_signed_area(pts: &[[f64; 2]]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        sum += cross_2d(a, b);
    }
    0.5 * sum
}

pub(super) fn fit_circle_loop(pts: &[[f64; 2]], tol_2d: f64) -> Option<([f64; 2], f64)> {
    let n = pts.len();
    if n < 12 {
        return None;
    }
    let p0 = pts[0];
    let p1 = pts[n / 3];
    let p2 = pts[(2 * n) / 3];
    let d = 2.0 * (p0[0] * (p1[1] - p2[1]) + p1[0] * (p2[1] - p0[1]) + p2[0] * (p0[1] - p1[1]));
    if d.abs() <= 1e-12 {
        return None;
    }
    let n0 = dot_2d(p0, p0);
    let n1 = dot_2d(p1, p1);
    let n2 = dot_2d(p2, p2);
    let cx = (n0 * (p1[1] - p2[1]) + n1 * (p2[1] - p0[1]) + n2 * (p0[1] - p1[1])) / d;
    let cy = (n0 * (p2[0] - p1[0]) + n1 * (p0[0] - p2[0]) + n2 * (p1[0] - p0[0])) / d;
    let center = [cx, cy];
    let radius = dist_2d(p0, center);
    if radius <= tol_2d {
        return None;
    }
    let radial_tol = (radius * 1e-4).max(tol_2d * 2.0);
    let mut total_sweep = 0.0;
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        if (dist_2d(a, center) - radius).abs() > radial_tol {
            return None;
        }
        let ang_a = (a[1] - cy).atan2(a[0] - cx);
        let ang_b = (b[1] - cy).atan2(b[0] - cx);
        let mut step = (ang_b - ang_a).rem_euclid(TAU);
        if step > PI {
            step -= TAU;
        }
        total_sweep += step;
    }
    if (total_sweep.abs() - TAU).abs() > 1e-3 {
        return None;
    }
    Some((center, radius))
}

pub(super) struct BodyCutLoops {
    pub(super) body_index: usize,
    pub(super) body_id: String,
    pub(super) loops: Vec<Vec<[f64; 2]>>,
}

pub(super) struct ArcGroup {
    center: [f64; 2],
    radius: f64,
    intervals: Vec<(f64, f64)>,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn generate_section_hatch_segments(
    body_cut_loops: &[BodyCutLoops],
    sec_origin: Point3,
    sec_normal: Vector3,
    face_index: &FaceOccluderIndex<'_, '_>,
    splitter_index: &SplitterIndex,
    basis: &CameraBasis,
    tol_2d: f64,
    depth_eps: f64,
    out: &mut Vec<ProjectedSegment>,
) {
    let mut min_pt = [f64::INFINITY; 2];
    let mut max_pt = [f64::NEG_INFINITY; 2];
    let mut min_loop_span = f64::INFINITY;

    for entry in body_cut_loops {
        for lp in &entry.loops {
            let mut lmin = [f64::INFINITY; 2];
            let mut lmax = [f64::NEG_INFINITY; 2];
            for &p in lp {
                min_pt[0] = min_pt[0].min(p[0]);
                min_pt[1] = min_pt[1].min(p[1]);
                max_pt[0] = max_pt[0].max(p[0]);
                max_pt[1] = max_pt[1].max(p[1]);
                lmin[0] = lmin[0].min(p[0]);
                lmin[1] = lmin[1].min(p[1]);
                lmax[0] = lmax[0].max(p[0]);
                lmax[1] = lmax[1].max(p[1]);
            }
            let span = (lmax[0] - lmin[0]).min(lmax[1] - lmin[1]);
            if span > tol_2d {
                min_loop_span = min_loop_span.min(span);
            }
        }
    }
    if !min_pt[0].is_finite() {
        return;
    }
    let overall_diag = (max_pt[0] - min_pt[0]).hypot(max_pt[1] - min_pt[1]);
    if overall_diag <= tol_2d {
        return;
    }
    let min_span = if min_loop_span.is_finite() {
        min_loop_span
    } else {
        overall_diag
    };
    let spacing = (overall_diag / 18.0)
        .min(min_span * 0.45)
        .max(overall_diag / 80.0)
        .max(tol_2d * 16.0);

    let (cut_u, cut_v) = CurveDef::basis(sec_normal);
    let (q_origin, _) = basis.project(sec_origin);
    let c0 = [cut_u.dot(basis.right), cut_u.dot(basis.up)];
    let c1 = [cut_v.dot(basis.right), cut_v.dot(basis.up)];
    let det = c0[0] * c1[1] - c1[0] * c0[1];
    if det.abs() <= 1e-12 {
        return;
    }
    let lift_2d_to_plane = |q: [f64; 2]| -> Point3 {
        let dq = sub_2d(q, q_origin);
        let u_cut = (dq[0] * c1[1] - dq[1] * c1[0]) / det;
        let v_cut = (c0[0] * dq[1] - c0[1] * dq[0]) / det;
        sec_origin + cut_u * u_cut + cut_v * v_cut
    };

    for entry in body_cut_loops {
        let mut t_min = f64::INFINITY;
        let mut t_max = f64::NEG_INFINITY;
        let mut st_loops: Vec<Vec<[f64; 2]>> = Vec::with_capacity(entry.loops.len());
        for lp in &entry.loops {
            let mut st_lp = Vec::with_capacity(lp.len());
            for &[x, y] in lp {
                let s = (x + y) / SQRT_2;
                let t = (y - x) / SQRT_2;
                t_min = t_min.min(t);
                t_max = t_max.max(t);
                st_lp.push([s, t]);
            }
            st_loops.push(st_lp);
        }
        if !t_min.is_finite() || t_max - t_min <= tol_2d {
            continue;
        }

        let k_start = (t_min / spacing).floor() as i64;
        let k_end = (t_max / spacing).ceil() as i64;
        let hatch_candidate = CandidateEdge {
            body_index: entry.body_index,
            source_body: entry.body_id.clone(),
            source_edge: None,
            adjacent_faces: Vec::new(),
            base_kind: ProjectedEdgeKind::Hatch,
            curve: CandidateCurve::Polyline(Vec::new()),
        };

        for k in k_start..=k_end {
            let tk = (k as f64 + 0.5) * spacing;
            if tk <= t_min || tk >= t_max {
                continue;
            }
            let mut s_cross = Vec::new();
            for st_lp in &st_loops {
                let n = st_lp.len();
                for i in 0..n {
                    let [s0, t0] = st_lp[i];
                    let [s1, t1] = st_lp[(i + 1) % n];
                    if (t0 <= tk && t1 > tk) || (t1 <= tk && t0 > tk) {
                        let frac = (tk - t0) / (t1 - t0);
                        s_cross.push(s0 + (s1 - s0) * frac);
                    }
                }
            }
            s_cross.sort_by(f64::total_cmp);
            for &[sa, sb] in s_cross.as_chunks::<2>().0 {
                if sb - sa <= tol_2d {
                    continue;
                }
                let q0 = [(sa - tk) / SQRT_2, (sa + tk) / SQRT_2];
                let q1 = [(sb - tk) / SQRT_2, (sb + tk) / SQRT_2];
                let p0 = lift_2d_to_plane(q0);
                let p1 = lift_2d_to_plane(q1);
                let mut visible_or_hidden = Vec::new();
                classify_line_segment(
                    p0,
                    p1,
                    &hatch_candidate,
                    face_index,
                    splitter_index,
                    basis,
                    tol_2d,
                    depth_eps,
                    &mut visible_or_hidden,
                );
                for seg in visible_or_hidden {
                    if seg.kind == ProjectedEdgeKind::Hatch {
                        out.push(seg);
                    }
                }
            }
        }
    }
}

pub(super) fn extract_projected_circles(
    segments: &[ProjectedSegment],
    tol: f64,
) -> Vec<([f64; 2], f64)> {
    let mut circles: Vec<([f64; 2], f64)> = Vec::new();
    let mut arc_groups: Vec<ArcGroup> = Vec::new();

    for seg in segments {
        match seg.curve {
            ProjectedCurve2D::Circle { center, radius } if radius > tol => {
                circles.push((center, radius));
            }
            ProjectedCurve2D::Arc {
                center,
                radius,
                start_angle,
                end_angle,
                ccw,
            } if radius > tol => {
                let sweep = arc_sweep(start_angle, end_angle, ccw);
                if sweep >= TAU - 1e-4 {
                    circles.push((center, radius));
                    continue;
                }
                let interval = if ccw {
                    (normalize_angle(start_angle), sweep)
                } else {
                    (normalize_angle(end_angle), sweep)
                };
                if let Some(group) = arc_groups
                    .iter_mut()
                    .find(|g| dist_2d(g.center, center) <= tol && (g.radius - radius).abs() <= tol)
                {
                    group.intervals.push(interval);
                } else {
                    arc_groups.push(ArcGroup {
                        center,
                        radius,
                        intervals: vec![interval],
                    });
                }
            }
            _ => {}
        }
    }

    for group in arc_groups {
        if angular_coverage_is_full(&group.intervals) {
            circles.push((group.center, group.radius));
        }
    }

    circles.sort_by(|a, b| {
        a.0[0]
            .total_cmp(&b.0[0])
            .then_with(|| a.0[1].total_cmp(&b.0[1]))
            .then_with(|| a.1.total_cmp(&b.1))
    });

    let mut unique: Vec<([f64; 2], f64)> = Vec::new();
    for (center, radius) in circles {
        if !unique
            .iter()
            .any(|(uc, ur)| dist_2d(*uc, center) <= tol && (*ur - radius).abs() <= tol)
        {
            unique.push((center, radius));
        }
    }
    unique
}

pub(super) fn angular_coverage_is_full(intervals: &[(f64, f64)]) -> bool {
    let mut linear: Vec<(f64, f64)> = Vec::with_capacity(intervals.len() * 2);
    for &(start, sweep) in intervals {
        let s = normalize_angle(start);
        let e = s + sweep.min(TAU);
        if e <= TAU {
            linear.push((s, e));
        } else {
            linear.push((s, TAU));
            linear.push((0.0, e - TAU));
        }
    }
    if linear.is_empty() {
        return false;
    }
    linear.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut covered = 0.0;
    let mut cur_s = linear[0].0;
    let mut cur_e = linear[0].1;
    for &(s, e) in &linear[1..] {
        if s <= cur_e + 1e-4 {
            cur_e = cur_e.max(e);
        } else {
            covered += cur_e - cur_s;
            cur_s = s;
            cur_e = e;
        }
    }
    covered += cur_e - cur_s;
    covered >= TAU - 1e-3
}

use super::*;

/// A straight edge between two vertices, minted once so both coedges of a seam share it.
pub(super) fn edge_between(
    sink: &mut Sink,
    a: EntityId,
    b: EntityId,
) -> Result<(EntityId, Sense), KernelError> {
    let (low, high, sense) = if a.value() <= b.value() {
        (a, b, Sense::Forward)
    } else {
        (b, a, Sense::Reversed)
    };
    if let Some(found) = sink
        .edges
        .iter()
        .find(|edge| edge.vertices == [low, high])
        .map(|edge| edge.id)
    {
        return Ok((found, sense));
    }
    let (Some(from), Some(to)) = (sink.point_of(low), sink.point_of(high)) else {
        return Err(KernelError::Degenerate {
            what: "a trim moved a seam to a corner the body does not have",
        });
    };
    Ok((sink.push_edge(line_between(from, to), [low, high]), sense))
}

// ---------------------------------------------------------------------------------------------
// Curved-curved / oblique rolling-ball NURBS ribbon + `parting` trim.
// ---------------------------------------------------------------------------------------------

pub(super) fn outward_normal_at(
    surface: &SurfaceDef,
    sense: Sense,
    u: f64,
    v: f64,
) -> Option<Vector3> {
    use crate::surface_eval::SurfaceEval;
    let n = surface.eval(u, v).normal.normalized()?;
    Some(match sense {
        Sense::Forward => n,
        Sense::Reversed => n * -1.0,
    })
}

pub(super) fn point_inside_face_uv(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    pt: Point3,
    step: f64,
    tolerance: Tolerance,
) -> bool {
    use crate::surface_eval::SurfaceEval;
    let Some(proj) = surface.closest_point(pt, None, tolerance.linear) else {
        return false;
    };
    let delta = proj.point - pt;
    let tan_err = if let Some(n) = surface.eval(proj.u, proj.v).normal.normalized() {
        (delta - n * delta.dot(n)).length()
    } else {
        delta.length()
    };
    if tan_err > step * 0.25 {
        return false;
    }
    crate::classify::point_in_face_uv(body, face, (proj.u, proj.v), tolerance)
}

/// Compute normal curvature `kappa_n` of `surface` (oriented by `sense`) at `point` along unit `tangent`.
fn normal_curvature_along(
    surface: &SurfaceDef,
    sense: Sense,
    point: Point3,
    tangent: Vector3,
    normal: Vector3,
    tol: f64,
) -> f64 {
    use crate::surface_eval::SurfaceEval;
    if matches!(surface, SurfaceDef::Plane { .. }) {
        return 0.0;
    }
    if let SurfaceDef::Nurbs(nurbs) = surface
        && let Some(pr) = surface.closest_point(point, None, tol)
    {
        let d2 = crate::nurbs_ops::evaluate_surface_d2(nurbs, pr.u, pr.v);
        let e = d2.du.dot(d2.du);
        let f = d2.du.dot(d2.dv);
        let g = d2.dv.dot(d2.dv);
        let det = e * g - f * f;
        if det.abs() > 1e-18 {
            let ru = tangent.dot(d2.du);
            let rv = tangent.dot(d2.dv);
            let wu = (ru * g - rv * f) / det;
            let wv = (e * rv - f * ru) / det;
            let s_dd = d2.duu * (wu * wu) + d2.duv * (2.0 * wu * wv) + d2.dvv * (wv * wv);
            return s_dd.dot(normal);
        }
    }
    let eps = (tol * 100.0).clamp(1e-5, 1e-3);
    let n_at = |pt: Point3| -> Option<Vector3> {
        let pr = surface.closest_point(pt, None, tol)?;
        outward_normal_at(surface, sense, pr.u, pr.v)
    };
    if let (Some(n_p), Some(n_m)) = (n_at(point + tangent * eps), n_at(point + tangent * (-eps))) {
        let dn_ds = (n_p - n_m) * (0.5 / eps);
        return -dn_ds.dot(tangent);
    }
    0.0
}

/// Build a degree-3 (`u`) by degree-5 (`v`) curvature-continuous (`G2`) NURBS ribbon surface
/// matching both support normals and normal curvatures along `ctrl_a` and `ctrl_b`.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_g2_ribbon_nurbs(
    surf_a: &SurfaceDef,
    sense_a: Sense,
    surf_b: &SurfaceDef,
    sense_b: Sense,
    ctrl_a: &[Point3],
    ctrl_b: &[Point3],
    ctrl_c: &[Point3],
    n_a_mid: Vector3,
    n_b_mid: Vector3,
    knots_u: Vec<f64>,
    tolerance: Tolerance,
) -> Result<(NurbsSurface, Vec<[Point3; 6]>), KernelError> {
    use crate::surface_eval::SurfaceEval;
    let n_u = ctrl_a.len();
    let mut control = Vec::with_capacity(n_u);
    let mut weights = Vec::with_capacity(n_u);
    let mut sections = Vec::with_capacity(n_u);
    for i in 0..n_u {
        let p0 = ctrl_a[i];
        let p5 = ctrl_b[i];
        let n_a = surf_a
            .closest_point(p0, None, tolerance.linear)
            .and_then(|pr| outward_normal_at(surf_a, sense_a, pr.u, pr.v))
            .unwrap_or(n_a_mid);
        let n_b = surf_b
            .closest_point(p5, None, tolerance.linear)
            .and_then(|pr| outward_normal_at(surf_b, sense_b, pr.u, pr.v))
            .unwrap_or(n_b_mid);
        let chord = p5 - p0;
        let chord_len = chord.length().max(tolerance.linear);
        let t_a = (chord - n_a * chord.dot(n_a))
            .normalized()
            .or_else(|| (ctrl_c[i] - p0).normalized())
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let t_b = (chord - n_b * chord.dot(n_b))
            .normalized()
            .or_else(|| (p5 - ctrl_c[i]).normalized())
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d_a = chord.dot(t_a).abs().max(chord_len * 0.25);
        let d_b = chord.dot(t_b).abs().max(chord_len * 0.25);
        let l_a = 1.4 * d_a;
        let l_b = 1.4 * d_b;
        let p1 = p0 + t_a * (l_a / 5.0);
        let p4 = p5 + t_b * (-l_b / 5.0);
        let kappa_a = normal_curvature_along(surf_a, sense_a, p0, t_a, n_a, tolerance.linear);
        let kappa_b = normal_curvature_along(surf_b, sense_b, p5, t_b, n_b, tolerance.linear);
        let off_a = (kappa_a * l_a * l_a / 20.0).clamp(-0.4 * chord_len, 0.4 * chord_len);
        let off_b = (kappa_b * l_b * l_b / 20.0).clamp(-0.4 * chord_len, 0.4 * chord_len);
        let p2 = p1 + (p1 - p0) + n_a * off_a;
        let p3 = p4 + (p4 - p5) + n_b * off_b;
        let sec = [p0, p1, p2, p3, p4, p5];
        sections.push(sec);
        control.push(sec.to_vec());
        weights.push(vec![1.0; 6]);
    }
    let knots_v = vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let ribbon_nurbs =
        NurbsSurface::new(3, 5, control, weights, knots_u, knots_v).map_err(|_| {
            KernelError::Degenerate {
                what: "G2 rolling-ball NURBS ribbon surface construction failed",
            }
        })?;
    Ok((ribbon_nurbs, sections))
}

/// Build a cross-section curve from either a circular quadratic section or a G2 degree-5 section.
pub(super) fn make_cross_section_curve(
    pa: Point3,
    pb: Point3,
    mid: Point3,
    w: f64,
    g2_sec: Option<&[Point3; 6]>,
) -> Result<CurveDef, KernelError> {
    if let Some(sec) = g2_sec {
        let mut pts = sec.to_vec();
        pts[0] = pa;
        pts[5] = pb;
        return Ok(CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(
                5,
                pts,
                vec![1.0; 6],
                vec![0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to construct G2 cross-section curve",
            })?,
        ));
    }
    Ok(CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(
            2,
            vec![pa, mid, pb],
            vec![1.0, w, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct circular cross-section curve",
        })?,
    ))
}

/// Flip a `PCurve` when its edge sense is reversed during sewing.
pub(super) fn flip_pcurve(p: &cadio_model::PCurve) -> cadio_model::PCurve {
    match p {
        cadio_model::PCurve::Line2 { from, to } => cadio_model::PCurve::Line2 {
            from: *to,
            to: *from,
        },
        cadio_model::PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => cadio_model::PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: *start + *span,
            span: -*span,
        },
        cadio_model::PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => cadio_model::PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: *start + *span,
            span: -*span,
        },
        cadio_model::PCurve::Nurbs2(n) => {
            let mut ctrl = n.control.clone();
            ctrl.reverse();
            let mut wts = n.weights.clone();
            wts.reverse();
            let u0 = *n.knots.first().unwrap_or(&0.0);
            let u1 = *n.knots.last().unwrap_or(&1.0);
            let knots: Vec<f64> = n.knots.iter().rev().map(|&k| u0 + u1 - k).collect();
            cadio_model::NurbsCurve2::new(n.degree, ctrl, wts, knots)
                .map(cadio_model::PCurve::Nurbs2)
                .unwrap_or_else(|_| p.clone())
        }
    }
}

/// Ensure every coedge on `face` has a synchronized `PCurve` verified by `pcurve::agrees`.
pub(super) fn ensure_face_pcurves(sink: &Sink, face: &mut Face, tolerance: Tolerance) {
    let Some(surf) = sink.surfaces.get(face.surface.0) else {
        return;
    };
    let dom = face.domain;
    for l in &mut face.loops {
        for c in &mut l.coedges {
            let Some(e) = sink.edges.iter().find(|e| e.id == c.edge) else {
                continue;
            };
            let Some(cv) = sink.curves.get(e.curve.0) else {
                continue;
            };
            let needs_proj = match &c.pcurve {
                None => true,
                Some(pc) => !crate::pcurve::agrees(surf, cv, pc, tolerance.linear * 16.0),
            };
            if needs_proj
                && let Some(pc) =
                    parting::PartingContext::project_curve_pcurve(surf, dom, cv, tolerance)
                && crate::pcurve::agrees(surf, cv, &pc, tolerance.linear * 64.0)
            {
                c.pcurve = Some(pc);
            }
        }
    }
}

/// If every control point of `ns` lies within `tol` of a single plane, return `(origin, normal)`
/// oriented to match the surface evaluation normal at `(u_mid, v_mid)`.
fn planar_nurbs_plane(ns: &NurbsSurface, tol: f64) -> Option<(Point3, Vector3)> {
    use crate::surface_eval::SurfaceEval;
    let ([u0, u1], [v0, v1]) = ns.domain();
    let u_mid = 0.5 * (u0 + u1);
    let v_mid = 0.5 * (v0 + v1);
    let ns_sdef = SurfaceDef::Nurbs(Box::new(ns.clone()));
    let mut sample_pts: Vec<Point3> = Vec::with_capacity(12);
    for iu in 0..4 {
        let u = u0 + (u1 - u0) * (iu as f64 / 4.0);
        for &v in &[v0, v_mid, v1] {
            sample_pts.push(ns_sdef.eval(u, v).point);
        }
    }
    let mut best_plane: Option<(f64, Point3, Vector3)> = None;
    for i in 0..sample_pts.len() {
        for j in (i + 1)..sample_pts.len() {
            for k in (j + 1)..sample_pts.len() {
                let cross = (sample_pts[j] - sample_pts[i]).cross(sample_pts[k] - sample_pts[i]);
                let area = cross.length();
                if area > 1e-12
                    && best_plane.is_none_or(|(ba, _, _)| area > ba)
                    && let Some(n) = cross.normalized()
                {
                    best_plane = Some((area, sample_pts[i], n));
                }
            }
        }
    }
    let (_, p0, mut plane_n) = best_plane?;
    let max_dev = ns
        .control
        .iter()
        .flatten()
        .map(|&cp| (cp - p0).dot(plane_n).abs())
        .fold(0.0_f64, f64::max);
    if max_dev > tol {
        return None;
    }
    let n_eval = ns_sdef.eval(u_mid, v_mid).normal;
    if plane_n.dot(n_eval) < 0.0 {
        plane_n = plane_n * -1.0;
    }
    Some((p0, plane_n))
}

/// Remove periodic/polar seams from a trimmed `SurfaceDef::Nurbs` face so `tessellate` meshes
/// non-seam patches cleanly: converts flat planar caps (such as polar loft caps) to `Plane`
/// without the degenerate seam edge, and splits single-seam non-planar NURBS walls at `u_mid`.
pub(super) fn unseam_nurbs_face(
    sink: &mut Sink,
    face: &mut Face,
    tolerance: Tolerance,
) -> Vec<Face> {
    use crate::surface_eval::SurfaceEval;

    if face.loops.len() != 1 {
        return Vec::new();
    }
    let Some(SurfaceDef::Nurbs(ns_box)) = sink.surfaces.get(face.surface.0) else {
        return Vec::new();
    };
    let ns_sdef = SurfaceDef::Nurbs(ns_box.clone());
    let ns = (**ns_box).clone();
    let mut dir_seen: BTreeMap<u64, (bool, bool)> = BTreeMap::new();
    for c in &face.loops[0].coedges {
        let entry = dir_seen.entry(c.edge.value()).or_insert((false, false));
        match c.sense {
            Sense::Forward => entry.0 = true,
            Sense::Reversed => entry.1 = true,
        }
    }
    let seam_ids: BTreeSet<u64> = dir_seen
        .into_iter()
        .filter_map(|(id, (f, r))| (f && r).then_some(id))
        .collect();
    let has_polar_edge = {
        let nu = ns.control.len();
        let nv = ns.control.first().map_or(0, Vec::len);
        let collapse_row = |r: &[Point3]| {
            r.first()
                .is_some_and(|p0| r.iter().all(|p| p.distance(*p0) <= tolerance.linear * 16.0))
        };
        let collapse_col = |j: usize| {
            ns.control.first().map(|r| r[j]).is_some_and(|p0| {
                ns.control
                    .iter()
                    .all(|r| r[j].distance(p0) <= tolerance.linear * 16.0)
            })
        };
        (nu > 1 && (collapse_row(&ns.control[0]) || collapse_row(&ns.control[nu - 1])))
            || (nv > 1 && (collapse_col(0) || collapse_col(nv - 1)))
    };
    if seam_ids.is_empty() && !has_polar_edge {
        return Vec::new();
    }

    let ([u0, u1], [v0, v1]) = ns.domain();
    let u_mid = 0.5 * (u0 + u1);

    // 1. Planar NURBS face with polar/periodic seam -> exact Plane with seam stripped.
    if let Some((p0, plane_n)) = planar_nurbs_plane(&ns, tolerance.linear * 16.0) {
        let cleaned: Vec<Coedge> = face.loops[0]
            .coedges
            .iter()
            .filter(|c| !seam_ids.contains(&c.edge.value()))
            .cloned()
            .map(|mut c| {
                c.pcurve = None;
                c
            })
            .collect();
        if cleaned.len() >= 3 {
            let closed_ok = (0..cleaned.len()).all(|idx| {
                let a = &cleaned[idx];
                let b = &cleaned[(idx + 1) % cleaned.len()];
                let end_v = sink.edges.iter().find(|e| e.id == a.edge).map(|e| {
                    if a.sense == Sense::Forward {
                        e.vertices[1]
                    } else {
                        e.vertices[0]
                    }
                });
                let start_v = sink.edges.iter().find(|e| e.id == b.edge).map(|e| {
                    if b.sense == Sense::Forward {
                        e.vertices[0]
                    } else {
                        e.vertices[1]
                    }
                });
                end_v.is_some() && end_v == start_v
            });
            if closed_ok {
                face.surface = sink.push_surface(SurfaceDef::plane(p0, plane_n));
                face.domain = None;
                face.loops[0].coedges = cleaned;
                ensure_face_pcurves(sink, face, tolerance);
                return Vec::new();
            }
        }
    }

    // 2. Non-planar single-seam NURBS face -> split across `u_mid` between existing vertices.
    if seam_ids.len() != 1 {
        return Vec::new();
    }
    let seam_id = *seam_ids.iter().next().expect("nonempty");
    let coedges = &face.loops[0].coedges;
    let seam_positions: Vec<usize> = coedges
        .iter()
        .enumerate()
        .filter_map(|(i, c)| (c.edge.value() == seam_id).then_some(i))
        .collect();
    if seam_positions.len() != 2 {
        return Vec::new();
    }
    let (pos0, pos1) = (seam_positions[0], seam_positions[1]);
    let mut chain_a: Vec<Coedge> = Vec::new();
    let mut i = (pos0 + 1) % coedges.len();
    while i != pos1 {
        chain_a.push(coedges[i].clone());
        i = (i + 1) % coedges.len();
    }
    let mut chain_b: Vec<Coedge> = Vec::new();
    i = (pos1 + 1) % coedges.len();
    while i != pos0 {
        chain_b.push(coedges[i].clone());
        i = (i + 1) % coedges.len();
    }
    let split_candidates = |chain: &[Coedge]| -> Vec<(usize, EntityId, f64, f64)> {
        let mut out = Vec::new();
        for split_idx in 1..chain.len() {
            let c = &chain[split_idx - 1];
            let Some(e) = sink.edges.iter().find(|e| e.id == c.edge) else {
                continue;
            };
            let vid = if c.sense == Sense::Forward {
                e.vertices[1]
            } else {
                e.vertices[0]
            };
            let Some(pt) = sink.point_of(vid) else {
                continue;
            };
            if let Some(pr) = ns_sdef.closest_point(pt, None, tolerance.linear) {
                out.push((split_idx, vid, pr.u, pr.v));
            }
        }
        out
    };
    let cands_a = split_candidates(&chain_a);
    let cands_b = split_candidates(&chain_b);
    let mut best_pair: Option<(f64, usize, EntityId, f64, usize, EntityId, f64)> = None;
    for &(ia, va, ua, vva) in &cands_a {
        for &(ib, vb, ub, vvb) in &cands_b {
            if va == vb || (vva - vvb).abs() < 0.5 * (v1 - v0) {
                continue;
            }
            let err = (ua - u_mid).abs() + (ub - u_mid).abs();
            if err <= 1e-2 && best_pair.is_none_or(|(be, ..)| err < be) {
                best_pair = Some((err, ia, va, vva, ib, vb, vvb));
            }
        }
    }
    let Some((_, ia, va, vva, ib, vb, vvb)) = best_pair else {
        return Vec::new();
    };
    let Ok((ns_low, ns_high)) = crate::nurbs_ops::split_surface_u(&ns, u_mid) else {
        return Vec::new();
    };
    let (Some(pa), Some(pb)) = (sink.point_of(va), sink.point_of(vb)) else {
        return Vec::new();
    };
    let straight_cv = CurveDef::line(pa, pb);
    let max_line_dev = (1..16)
        .map(|s| {
            let t = s as f64 / 16.0;
            let p_surf = ns_sdef.eval(u_mid, vva + (vvb - vva) * t).point;
            p_surf.distance(straight_cv.point_at(t))
        })
        .fold(0.0_f64, f64::max);
    let split_cv = if max_line_dev <= tolerance.linear * 0.5 {
        straight_cv
    } else if let Ok(mut ctrl) =
        fit_uniform_cubic(|t| ns_sdef.eval(u_mid, vva + (vvb - vva) * t).point, 8)
    {
        let n_c = ctrl.len();
        ctrl[0] = pa;
        ctrl[n_c - 1] = pb;
        CurveDef::Nurbs(
            cadio_model::NurbsCurve::new(3, ctrl, vec![1.0; n_c], uniform_cubic_knots(8))
                .unwrap_or_else(|_| unreachable!()),
        )
    } else {
        straight_cv
    };
    let split_e = sink.push_edge(split_cv, [va, vb]);

    let (a_pre, a_post) = chain_a.split_at(ia);
    let (b_pre, b_post) = chain_b.split_at(ib);

    let mut loop_1: Vec<Coedge> = Vec::with_capacity(a_pre.len() + b_post.len() + 2);
    loop_1.extend(a_pre.iter().cloned());
    loop_1.push(Coedge {
        edge: split_e,
        sense: Sense::Forward,
        pcurve: None,
    });
    loop_1.extend(b_post.iter().cloned());
    loop_1.push(coedges[pos0].clone());
    for c in &mut loop_1 {
        c.pcurve = None;
    }

    let mut loop_2: Vec<Coedge> = Vec::with_capacity(a_post.len() + b_pre.len() + 2);
    loop_2.extend(a_post.iter().cloned());
    loop_2.push(coedges[pos1].clone());
    loop_2.extend(b_pre.iter().cloned());
    loop_2.push(Coedge {
        edge: split_e,
        sense: Sense::Reversed,
        pcurve: None,
    });
    for c in &mut loop_2 {
        c.pcurve = None;
    }

    let avg_u = |loop_cs: &[Coedge]| -> f64 {
        let mut sum = 0.0;
        let mut cnt = 0usize;
        for c in loop_cs {
            if c.edge.value() == seam_id || c.edge == split_e {
                continue;
            }
            if let Some(e) = sink.edges.iter().find(|e| e.id == c.edge)
                && let Some(cv) = sink.curves.get(e.curve.0)
                && let Some(pr) = ns_sdef.closest_point(cv.point_at(0.5), None, tolerance.linear)
            {
                sum += pr.u;
                cnt += 1;
            }
        }
        if cnt > 0 { sum / cnt as f64 } else { u_mid }
    };
    let (low_loop, high_loop) = if avg_u(&loop_1) <= avg_u(&loop_2) {
        (loop_1, loop_2)
    } else {
        (loop_2, loop_1)
    };

    let (lu, lv) = ns_low.domain();
    let (hu, hv) = ns_high.domain();
    face.surface = sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_low)));
    face.domain = Some(Domain::new(lu[0], lu[1], lv[0], lv[1]));
    face.loops[0].coedges = low_loop;
    ensure_face_pcurves(sink, face, tolerance);

    let mut other_face = Face {
        id: sink.builder.id(),
        surface: sink.push_surface(SurfaceDef::Nurbs(Box::new(ns_high))),
        sense: face.sense,
        loops: vec![Loop {
            coedges: high_loop,
            split: None,
            internal: false,
        }],
        domain: Some(Domain::new(hu[0], hu[1], hv[0], hv[1])),
        tolerance: face.tolerance,
    };
    ensure_face_pcurves(sink, &mut other_face, tolerance);
    vec![other_face]
}

/// Rolling-ball NURBS ribbon blend along a curved or curved-face edge, trimmed via `parting`.
pub(super) fn rolling_ball_nurbs_blend(
    body: &Body,
    edge_id: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    rolling_ball_nurbs_blend_law(body, edge_id, &RadiusLaw::Constant(radius), None, tolerance)
}

/// Variable-radius or chordal-width rolling-ball NURBS ribbon blend along an arbitrary `CurveDef`
/// (`Line`, `Arc`, `Circle`, `Nurbs`), supporting both closed loops and open edges.
pub(super) fn rolling_ball_nurbs_blend_law(
    body: &Body,
    edge_id: EntityId,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    rolling_ball_nurbs_blend_law_with_continuity(
        body,
        edge_id,
        law,
        chord_width,
        BlendContinuity::G1Circular,
        tolerance,
    )
}

/// Extract the active C^0-bounded smooth NURBS panel containing `uv_in`, returning both the
/// smoothly extrapolated evaluation surface and the un-extrapolated active panel domain (when split).
pub(super) fn eval_surface_for_edge(
    surf: &SurfaceDef,
    uv_in: (f64, f64),
) -> (SurfaceDef, Option<Domain>) {
    use crate::surface_eval::SurfaceEval;
    let SurfaceDef::Nurbs(orig) = surf else {
        return (surf.clone(), None);
    };
    if let Some((p0, n)) = planar_nurbs_plane(orig, 1e-5) {
        return (SurfaceDef::plane(p0, n), None);
    }
    let mut panel = (**orig).clone();
    let ([u_min, u_max], [v_min, v_max]) = panel.domain();
    let collect_c0_splits = |knots: &[f64], deg: usize, lo: f64, hi: f64| -> Vec<f64> {
        let mut splits = Vec::new();
        let mut idx = 0;
        while idx < knots.len() {
            let k = knots[idx];
            let mut end = idx + 1;
            while end < knots.len() && (knots[end] - k).abs() <= 1e-12 {
                end += 1;
            }
            let mult = end - idx;
            if mult >= deg && k > lo + 1e-9 && k < hi - 1e-9 {
                splits.push(k);
            }
            idx = end;
        }
        splits
    };

    let c0_u = collect_c0_splits(&panel.knots_u, panel.degree_u, u_min, u_max);
    let split_u_hi = c0_u.iter().copied().find(|&k| k > uv_in.0 + 1e-9);
    let split_u_lo = c0_u.iter().copied().rfind(|&k| k < uv_in.0 - 1e-9);
    let did_split_u = split_u_hi.is_some() || split_u_lo.is_some();
    if let Some(u_hi) = split_u_hi
        && let Ok((left, _)) = crate::nurbs_ops::split_surface_u(&panel, u_hi)
    {
        panel = left;
    }
    if let Some(u_lo) = split_u_lo
        && let Ok((_, right)) = crate::nurbs_ops::split_surface_u(&panel, u_lo)
    {
        panel = right;
    }

    let c0_v = collect_c0_splits(&panel.knots_v, panel.degree_v, v_min, v_max);
    let split_v_hi = c0_v.iter().copied().find(|&k| k > uv_in.1 + 1e-9);
    let split_v_lo = c0_v.iter().copied().rfind(|&k| k < uv_in.1 - 1e-9);
    let did_split_v = split_v_hi.is_some() || split_v_lo.is_some();
    if let Some(v_hi) = split_v_hi
        && let Ok((bot, _)) = crate::nurbs_ops::split_surface_v(&panel, v_hi)
    {
        panel = bot;
    }
    if let Some(v_lo) = split_v_lo
        && let Ok((_, top)) = crate::nurbs_ops::split_surface_v(&panel, v_lo)
    {
        panel = top;
    }

    let (pu, pv) = surf.period();
    let ([pu0, pu1], [pv0, pv1]) = panel.domain();
    let panel_dom = (did_split_u || did_split_v).then(|| Domain::new(pu0, pu1, pv0, pv1));
    let panel_surf = SurfaceDef::Nurbs(Box::new(panel.clone()));
    let closed_u_unsplit = !did_split_u
        && panel_surf
            .eval(pu0, 0.5 * (pv0 + pv1))
            .point
            .distance(panel_surf.eval(pu1, 0.5 * (pv0 + pv1)).point)
            <= 1e-6;
    let closed_v_unsplit = !did_split_v
        && panel_surf
            .eval(0.5 * (pu0 + pu1), pv0)
            .point
            .distance(panel_surf.eval(0.5 * (pu0 + pu1), pv1).point)
            <= 1e-6;
    let du = (pu1 - pu0).abs() * 0.05;
    let dv = (pv1 - pv0).abs() * 0.05;
    let edge_nondegenerate = |u_side: bool, at_low: bool| -> bool {
        if u_side {
            let u = if at_low { pu0 } else { pu1 };
            panel_surf
                .eval(u, pv0)
                .point
                .distance(panel_surf.eval(u, pv1).point)
                > 1e-6
        } else {
            let v = if at_low { pv0 } else { pv1 };
            panel_surf
                .eval(pu0, v)
                .point
                .distance(panel_surf.eval(pu1, v).point)
                > 1e-6
        }
    };
    if (did_split_u || (pu.is_none() && !closed_u_unsplit)) && du > 1e-9 {
        if edge_nondegenerate(true, true)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::LowU,
                du,
            )
        {
            panel = ext;
        }
        if edge_nondegenerate(true, false)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::HighU,
                du,
            )
        {
            panel = ext;
        }
    }
    if (did_split_v || (pv.is_none() && !closed_v_unsplit)) && dv > 1e-9 {
        if edge_nondegenerate(false, true)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::LowV,
                dv,
            )
        {
            panel = ext;
        }
        if edge_nondegenerate(false, false)
            && let Ok(ext) = crate::nurbs_ops::extrapolate_surface(
                &panel,
                crate::nurbs_ops::SurfaceSide::HighV,
                dv,
            )
        {
            panel = ext;
        }
    }
    (SurfaceDef::Nurbs(Box::new(panel)), panel_dom)
}

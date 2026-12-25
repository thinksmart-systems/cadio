//! Offset-surface construction and rolling-ball center spine solving (`O_A ∩ O_B`) across
//! analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`, `Revolution`) and `Nurbs` supports.

use super::super::*;
use crate::surface_eval::SurfaceEval;

/// Solved rolling-ball center spine with orthogonally projected contact rails and exact unit normals.
pub(super) struct SolvedSpine {
    pub(super) sign: f64,
    pub(super) closed: bool,
    pub(super) centers: Vec<Point3>,
    pub(super) qa_pts: Vec<Point3>,
    pub(super) qb_pts: Vec<Point3>,
    pub(super) n_a_mid: Vector3,
    pub(super) n_b_mid: Vector3,
}

/// Reason an exact offset surface could not be constructed for a candidate ball sign.
#[derive(Debug, Clone)]
pub(super) enum OffsetError {
    /// Requested radius exceeds the concave radius of curvature of the support surface.
    InfeasibleConcaveRadius {
        face_id: EntityId,
        support_radius: f64,
        requested_radius: f64,
    },
    /// Degenerate surface normal or invalid geometry.
    Degenerate,
}

/// Construct the exact signed rolling-ball offset surface `O = offset(surf, sign * sense * R)`.
///
/// Analytic offsets are returned for `Plane`, `Cylinder`, `Sphere`, `Torus`, and regular `Cone`;
/// `Revolution`, `Nurbs`, and `Extrusion` use exact `SurfaceDef::Offset` after verifying local
/// concave curvature feasibility so an infeasible radius is refused explicitly rather than clamped.
pub(super) fn offset_surface_for_ball(
    face_id: EntityId,
    surf: &SurfaceDef,
    face_sense: Sense,
    domain: Option<Domain>,
    material_sign: f64,
    radius: f64,
    tolerance: Tolerance,
) -> Result<SurfaceDef, OffsetError> {
    let sense_sign = match face_sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    let signed_d = material_sign * sense_sign * radius;
    let min_r = tolerance.linear() * 4.0;

    match surf {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(OffsetError::Degenerate)?;
            Ok(SurfaceDef::Plane {
                origin: *origin + n * signed_d,
                normal: n,
            })
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius: r,
        } => {
            let r_new = *r + signed_d;
            if !r_new.is_finite() || r_new <= min_r {
                return Err(OffsetError::InfeasibleConcaveRadius {
                    face_id,
                    support_radius: *r,
                    requested_radius: radius,
                });
            }
            Ok(SurfaceDef::Cylinder {
                origin: *origin,
                axis: *axis,
                radius: r_new,
            })
        }
        SurfaceDef::Sphere { centre, radius: r } => {
            let r_new = *r + signed_d;
            if !r_new.is_finite() || r_new <= min_r {
                return Err(OffsetError::InfeasibleConcaveRadius {
                    face_id,
                    support_radius: *r,
                    requested_radius: radius,
                });
            }
            Ok(SurfaceDef::Sphere {
                centre: *centre,
                radius: r_new,
            })
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let r_new = *minor_radius + signed_d;
            if !r_new.is_finite() || r_new <= min_r {
                return Err(OffsetError::InfeasibleConcaveRadius {
                    face_id,
                    support_radius: *minor_radius,
                    requested_radius: radius,
                });
            }
            Ok(SurfaceDef::Torus {
                centre: *centre,
                axis: *axis,
                major_radius: *major_radius,
                minor_radius: r_new,
            })
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis_u = axis.normalized().ok_or(OffsetError::Degenerate)?;
            if !slope.is_finite() || slope.abs() <= 1e-12 {
                return Err(OffsetError::Degenerate);
            }
            if let Some(dom) = domain {
                let mut r_min = f64::INFINITY;
                let hyp = (1.0 + slope * slope).sqrt();
                for v in [dom.v0, 0.5 * (dom.v0 + dom.v1), dom.v1] {
                    let rc = (slope * v).abs() * hyp;
                    if rc > 0.0 {
                        r_min = r_min.min(rc);
                    }
                }
                if signed_d < 0.0 && r_min.is_finite() && -signed_d >= r_min - min_r {
                    return Err(OffsetError::InfeasibleConcaveRadius {
                        face_id,
                        support_radius: r_min,
                        requested_radius: radius,
                    });
                }
                let v_mid = 0.5 * (dom.v0 + dom.v1);
                let n_sign = if slope * v_mid >= 0.0 { 1.0 } else { -1.0 };
                let shift = -signed_d * n_sign * hyp / *slope;
                let analytic = SurfaceDef::Cone {
                    apex: *apex + axis_u * shift,
                    axis: axis_u,
                    slope: *slope,
                };
                // Verify analytic shifted cone agrees with exact normal offset at domain midpoint.
                let base_s = surf.eval(0.5 * (dom.u0 + dom.u1), v_mid);
                let expected_pt = base_s.point + base_s.normal * signed_d;
                if let Some(proj) = analytic.closest_point(expected_pt, None, tolerance.linear())
                    && proj.distance <= tolerance.linear() * 4.0
                {
                    return Ok(analytic);
                }
            }
            Ok(SurfaceDef::Offset {
                base: Box::new(surf.clone()),
                distance: signed_d,
            })
        }
        other => {
            if let Some(dom) = domain {
                // Verify the offset surface does not collapse past a concave focal surface across the face.
                let mut any_valid = false;
                let mut worst_r = f64::INFINITY;
                for iu in 0..=4 {
                    let u = dom.u0 + (dom.u1 - dom.u0) * (iu as f64 / 4.0);
                    for iv in 0..=4 {
                        let v = dom.v0 + (dom.v1 - dom.v0) * (iv as f64 / 4.0);
                        let curv = other.curvature(u, v);
                        let mut ok_here = true;
                        for k in curv.principal {
                            if 1.0 - signed_d * k <= 1e-3 {
                                ok_here = false;
                                if k.abs() > 1e-12 {
                                    worst_r = worst_r.min(1.0 / k.abs());
                                }
                            }
                        }
                        if ok_here {
                            any_valid = true;
                        }
                    }
                }
                if !any_valid && worst_r.is_finite() {
                    return Err(OffsetError::InfeasibleConcaveRadius {
                        face_id,
                        support_radius: worst_r,
                        requested_radius: radius,
                    });
                }
            }
            Ok(SurfaceDef::Offset {
                base: Box::new(other.clone()),
                distance: signed_d,
            })
        }
    }
}

/// Compute a generous parameter domain for SSI on `surf` (covering bridged/chamfered pairs).
pub(super) fn ssi_domain(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    radius: f64,
) -> Option<Domain> {
    let pad = (radius * 2.5).max(1.0);
    match surf {
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Sphere { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain);
            Some(dom.unwrap_or_else(|| {
                Domain::new(
                    0.0,
                    TAU,
                    -std::f64::consts::FRAC_PI_2 + 1e-4,
                    std::f64::consts::FRAC_PI_2 - 1e-4,
                )
            }))
        }
        SurfaceDef::Plane { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
            Some(Domain::new(
                dom.u0 - pad,
                dom.u1 + pad,
                dom.v0 - pad,
                dom.v1 + pad,
            ))
        }
        SurfaceDef::Cylinder { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
            let (u0, u1) = if (dom.u1 - dom.u0).abs() >= TAU - 0.25 {
                (0.0, TAU)
            } else {
                (dom.u0 - 0.25, dom.u1 + 0.25)
            };
            Some(Domain::new(u0, u1, dom.v0 - pad, dom.v1 + pad))
        }
        SurfaceDef::Cone { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
            let (u0, u1) = if (dom.u1 - dom.u0).abs() >= TAU - 0.25 {
                (0.0, TAU)
            } else {
                (dom.u0 - 0.25, dom.u1 + 0.25)
            };
            let v0 = if dom.v0 > 0.0 {
                (dom.v0 - pad).max(1e-4)
            } else {
                dom.v0 - pad
            };
            let v1 = if dom.v1 < 0.0 {
                (dom.v1 + pad).min(-1e-4)
            } else {
                dom.v1 + pad
            };
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Torus { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
            let (u0, u1) = if (dom.u1 - dom.u0).abs() >= TAU - 0.25 {
                (0.0, TAU)
            } else {
                (dom.u0 - 0.25, dom.u1 + 0.25)
            };
            let (v0, v1) = if (dom.v1 - dom.v0).abs() >= TAU - 0.25 {
                (0.0, TAU)
            } else {
                (dom.v0 - 0.5, dom.v1 + 0.5)
            };
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Revolution { .. } => {
            let dom = parting::PartingContext::face_domain(body, face).or(face.domain)?;
            let (u0, u1) = if (dom.u1 - dom.u0).abs() >= TAU - 0.25 {
                (0.0, TAU)
            } else {
                (dom.u0 - 0.25, dom.u1 + 0.25)
            };
            Some(Domain::new(u0, u1, dom.v0.max(0.0), dom.v1.min(1.0)))
        }
        _ => parting::PartingContext::face_domain(body, face).or(face.domain),
    }
}

/// Test whether 3D point `pt` projects onto trimmed `face` within `slack`.
pub(super) fn point_on_face(
    body: &Body,
    face: &Face,
    surf: &SurfaceDef,
    pt: Point3,
    slack: f64,
    tol: Tolerance,
) -> bool {
    if let Some(frame) = frame_of(body, face.id) {
        return inside_face(body, face.id, frame, pt, slack);
    }
    point_inside_face_uv(body, face, surf, pt, slack, tol)
}

/// Solve the rolling-ball center spine `c(s) = O_A ∩ O_B` and orthogonally project contact rails
/// `p_A(s), p_B(s)` onto `fa` and `fb`, verifying strict ball distance `||p - c|| == radius`.
#[allow(clippy::too_many_arguments)]
pub(super) fn solve_rolling_ball_spine(
    body: &Body,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    radius: f64,
    tol: Tolerance,
    bridge_hint: Option<Point3>,
    preferred_signs: &[f64],
) -> Result<SolvedSpine, KernelError> {
    let Some(dom_a) = ssi_domain(body, fa, surf_a, radius) else {
        return Err(refuse(
            "face_a lacks a bounded domain for rolling-ball intersection",
        ));
    };
    let Some(dom_b) = ssi_domain(body, fb, surf_b, radius) else {
        return Err(refuse(
            "face_b lacks a bounded domain for rolling-ball intersection",
        ));
    };
    let raw_dom_a = parting::PartingContext::face_domain(body, fa).or(fa.domain);
    let raw_dom_b = parting::PartingContext::face_domain(body, fb).or(fb.domain);

    let mut concave_err: Option<(EntityId, f64, f64)> = None;
    let mut best: Option<(f64, SolvedSpine)> = None;

    for &sign in preferred_signs {
        let off_a =
            match offset_surface_for_ball(fa.id, surf_a, fa.sense, raw_dom_a, sign, radius, tol) {
                Ok(s) => s,
                Err(OffsetError::InfeasibleConcaveRadius {
                    face_id,
                    support_radius,
                    requested_radius,
                }) => {
                    concave_err.get_or_insert((face_id, support_radius, requested_radius));
                    continue;
                }
                Err(OffsetError::Degenerate) => continue,
            };
        let off_b =
            match offset_surface_for_ball(fb.id, surf_b, fb.sense, raw_dom_b, sign, radius, tol) {
                Ok(s) => s,
                Err(OffsetError::InfeasibleConcaveRadius {
                    face_id,
                    support_radius,
                    requested_radius,
                }) => {
                    concave_err.get_or_insert((face_id, support_radius, requested_radius));
                    continue;
                }
                Err(OffsetError::Degenerate) => continue,
            };

        let Ok(crate::ssi::SsiOutcome::Transverse { branches }) =
            crate::ssi::intersect_surfaces(&off_a, dom_a, &off_b, dom_b, tol)
        else {
            continue;
        };

        for branch in branches {
            let Some(cand) =
                refine_branch(body, fa, fb, surf_a, surf_b, &branch, sign, radius, tol)
            else {
                continue;
            };
            let mid =
                cand.qa_pts[cand.qa_pts.len() / 2].midpoint(cand.qb_pts[cand.qb_pts.len() / 2]);
            let score = bridge_hint.map_or(0.0, |h| mid.distance(h));
            if best.as_ref().is_none_or(|(b, _)| score < *b) {
                best = Some((score, cand));
            }
        }
        if best.is_some() && bridge_hint.is_none() {
            break;
        }
    }

    if let Some((_, sol)) = best {
        return Ok(sol);
    }
    if let Some((face_id, support_r, req_r)) = concave_err {
        return Err(refuse(format!(
            "rolling-ball radius {req_r} exceeds concave support radius {support_r:.4} on Face({})",
            face_id.value()
        )));
    }
    Err(refuse(
        "no valid rolling-ball contact rail exists between the two faces at this radius (offset surfaces do not intersect over support domains)",
    ))
}

#[allow(clippy::too_many_arguments)]
fn refine_branch(
    body: &Body,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    branch: &crate::ssi::SsiBranch,
    sign: f64,
    radius: f64,
    tol: Tolerance,
) -> Option<SolvedSpine> {
    let n_samples =
        adaptive_spine_samples(|t| branch.curve_3d.point_at(t), None, branch.closed, tol).max(16);

    let refine_station = |t: f64| -> Option<(Point3, Point3, Point3, Vector3, Vector3)> {
        let mut c = branch.curve_3d.point_at(t);
        let h = 1e-4;
        let tk = if branch.closed {
            let tm = (t - h).rem_euclid(1.0);
            let tp = (t + h).rem_euclid(1.0);
            (branch.curve_3d.point_at(tp) - branch.curve_3d.point_at(tm)).normalized()
        } else {
            (branch.curve_3d.point_at((t + h).min(1.0))
                - branch.curve_3d.point_at((t - h).max(0.0)))
            .normalized()
        }?;
        let c0 = c;
        for _ in 0..20 {
            let pa = surf_a.closest_point(c, None, tol.linear() * 0.01)?;
            let pb = surf_b.closest_point(c, None, tol.linear() * 0.01)?;
            let na = outward_normal_at(surf_a, fa.sense, pa.u, pa.v)?;
            let nb = outward_normal_at(surf_b, fb.sense, pb.u, pb.v)?;
            let qa = pa.point;
            let qb = pb.point;
            let f0 = (c - qa).dot(na) - sign * radius;
            let f1 = (c - qb).dot(nb) - sign * radius;
            let f2 = (c - c0).dot(tk);
            if f0.abs().max(f1.abs()).max(f2.abs()) <= tol.linear() * 1e-2 {
                // Verify strict ball distance (not merely signed plane distance).
                let da = (c.distance(qa) - radius).abs();
                let db = (c.distance(qb) - radius).abs();
                if da <= tol.linear() * 64.0 && db <= tol.linear() * 64.0 {
                    return Some((c, qa, qb, na, nb));
                }
                return None;
            }
            let dc = solve3([
                [na.x, na.y, na.z, -f0],
                [nb.x, nb.y, nb.z, -f1],
                [tk.x, tk.y, tk.z, -f2],
            ])?;
            c = c + Vector3::from(dc);
        }
        None
    };

    let mut t_start = 0.0;
    let mut t_end = 1.0;
    if !branch.closed {
        let probe_cnt = 64usize;
        let mut inside_flags = Vec::with_capacity(probe_cnt + 1);
        for i in 0..=probe_cnt {
            let t = i as f64 / probe_cnt as f64;
            let ok = if let Some((_, qa, qb, na, nb)) = refine_station(t) {
                na.dot(nb).abs() < 1.0 - 1e-4
                    && point_on_face(body, fa, surf_a, qa, tol.linear() * 32.0, tol)
                    && point_on_face(body, fb, surf_b, qb, tol.linear() * 32.0, tol)
            } else {
                false
            };
            inside_flags.push(ok);
        }
        let first_ok = inside_flags.iter().position(|&b| b)?;
        let last_ok = inside_flags.iter().rposition(|&b| b).unwrap_or(first_ok);
        if last_ok <= first_ok + 1 {
            return None;
        }
        let refine_bound = |mut t_in: f64, mut t_out: f64| -> f64 {
            for _ in 0..28 {
                let tm = 0.5 * (t_in + t_out);
                let ok = if let Some((_, qa, qb, _, _)) = refine_station(tm) {
                    point_on_face(body, fa, surf_a, qa, tol.linear() * 0.1, tol)
                        && point_on_face(body, fb, surf_b, qb, tol.linear() * 0.1, tol)
                } else {
                    false
                };
                if ok {
                    t_in = tm;
                } else {
                    t_out = tm;
                }
            }
            t_in
        };
        t_start = if first_ok > 0 {
            refine_bound(
                first_ok as f64 / probe_cnt as f64,
                (first_ok - 1) as f64 / probe_cnt as f64,
            )
        } else {
            0.0
        };
        t_end = if last_ok < probe_cnt {
            refine_bound(
                last_ok as f64 / probe_cnt as f64,
                (last_ok + 1) as f64 / probe_cnt as f64,
            )
        } else {
            1.0
        };
        if t_end - t_start <= 1e-4 {
            return None;
        }
    }

    let mut centers = Vec::with_capacity(n_samples + 1);
    let mut qa_pts = Vec::with_capacity(n_samples + 1);
    let mut qb_pts = Vec::with_capacity(n_samples + 1);
    let mut na_pts = Vec::with_capacity(n_samples + 1);
    let mut nb_pts = Vec::with_capacity(n_samples + 1);
    for k in 0..=n_samples {
        let u = k as f64 / n_samples as f64;
        let t = t_start + (t_end - t_start) * u;
        let (c, qa, qb, na, nb) = refine_station(t)?;
        if na.dot(nb).abs() >= 1.0 - 1e-4 {
            return None;
        }
        centers.push(c);
        qa_pts.push(qa);
        qb_pts.push(qb);
        na_pts.push(na);
        nb_pts.push(nb);
    }
    let mid_idx = n_samples / 2;
    if !point_on_face(body, fa, surf_a, qa_pts[mid_idx], tol.linear() * 32.0, tol)
        || !point_on_face(body, fb, surf_b, qb_pts[mid_idx], tol.linear() * 32.0, tol)
    {
        return None;
    }
    if branch.closed {
        centers[n_samples] = centers[0];
        qa_pts[n_samples] = qa_pts[0];
        qb_pts[n_samples] = qb_pts[0];
        na_pts[n_samples] = na_pts[0];
        nb_pts[n_samples] = nb_pts[0];
    }
    Some(SolvedSpine {
        sign,
        closed: branch.closed,
        n_a_mid: na_pts[mid_idx],
        n_b_mid: nb_pts[mid_idx],
        centers,
        qa_pts,
        qb_pts,
    })
}

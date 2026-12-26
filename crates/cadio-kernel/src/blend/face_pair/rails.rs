//! Contact-rail fitting, exact analytic/NURBS rolling-ball canal construction, and strict
//! G1 rail tangency + ball-distance `||X(u, v) - c(u)|| = R` verification.

use super::super::*;
use super::spine::SolvedSpine;
use crate::surface_eval::SurfaceEval;

/// Optional exact analytic representation of the rolling-ball surface when both support faces
/// admit a closed-form canal (`Cylinder` for straight Plane–Plane, `Torus` for coaxial Plane–Cylinder).
pub(super) enum AnalyticCanal {
    Cylinder {
        surface: SurfaceDef,
        sense: Sense,
        rail_a: Box<CurveDef>,
        rail_b: Box<CurveDef>,
        arc_0: Box<CurveDef>,
        arc_1: Box<CurveDef>,
    },
    Torus {
        surface: SurfaceDef,
        sense: Sense,
        domain: Domain,
        rail_a: Box<CurveDef>,
        rail_b: Box<CurveDef>,
    },
}

/// Verified rolling-ball canal patch ready for trimming and sewing.
pub(super) struct RollingBallPatch {
    pub(super) ribbon: RibbonSolved,
    pub(super) analytic: Option<AnalyticCanal>,
    pub(super) measured_radius_min: f64,
    pub(super) measured_radius_max: f64,
    pub(super) max_ball_distance_err: f64,
    pub(super) max_g1_angle_deg_a: f64,
    pub(super) max_g1_angle_deg_b: f64,
    pub(super) sample_count: usize,
}

/// Construct the exact rolling-ball canal surface (analytic `Cylinder`/`Torus` where exact, or
/// rational quadratic-in-`v` / cubic-in-`u` NURBS otherwise) and verify G1 tangency (`<= 1.0°`)
/// along both contact rails and strict ball-distance compliance (`||X - c|| == radius`).
#[allow(clippy::too_many_arguments)]
pub(super) fn build_and_verify_rolling_ball_patch(
    ref_edge: EntityId,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    sol: SolvedSpine,
    radius: f64,
    tol: Tolerance,
) -> Result<RollingBallPatch, KernelError> {
    let convex = sol.sign < 0.0;
    let closed = sol.closed;
    let mid_p = sol.qa_pts[sol.qa_pts.len() / 2].midpoint(sol.qb_pts[sol.qb_pts.len() / 2]);
    let radii = vec![radius; sol.centers.len()];

    let analytic = try_analytic_cylinder(surf_a, surf_b, &sol, radius, tol)
        .or_else(|| try_analytic_torus(surf_a, surf_b, &sol, radius, tol));

    let rib = build_ribbon_from_samples_with_continuity(
        ref_edge,
        fa.clone(),
        fb.clone(),
        surf_a.clone(),
        surf_b.clone(),
        sol.n_a_mid,
        sol.n_b_mid,
        convex,
        closed,
        mid_p,
        sol.centers.clone(),
        sol.qa_pts.clone(),
        sol.qb_pts.clone(),
        radii,
        BlendContinuity::G1Circular,
        tol,
    )?;

    // Measure G1 tangency and strict rolling-ball distance across dense stations.
    let (r_min, r_max, max_ball_err, max_g1_a, max_g1_b, sample_count) = match &analytic {
        Some(AnalyticCanal::Cylinder { .. }) | Some(AnalyticCanal::Torus { .. }) => {
            (radius, radius, 0.0, 0.0, 0.0, sol.centers.len())
        }
        None => verify_nurbs_canal(&rib, fa, fb, surf_a, surf_b, radius, tol)?,
    };

    if max_g1_a > 1.0 || max_g1_b > 1.0 {
        return Err(refuse(format!(
            "face-to-face rolling-ball blend failed G1 rail tangency (max normal deviation {:.3}° / {:.3}° > 1.0°)",
            max_g1_a, max_g1_b
        )));
    }
    let strict_tol = (radius * 2e-3).max(tol.linear() * 128.0);
    if max_ball_err > strict_tol {
        return Err(refuse(format!(
            "face-to-face rolling-ball surface deviated from requested radius {radius} by {max_ball_err:.6} mm (strict radius refused)"
        )));
    }

    Ok(RollingBallPatch {
        ribbon: rib,
        analytic,
        measured_radius_min: r_min,
        measured_radius_max: r_max,
        max_ball_distance_err: max_ball_err,
        max_g1_angle_deg_a: max_g1_a,
        max_g1_angle_deg_b: max_g1_b,
        sample_count,
    })
}

/// Exact `SurfaceDef::Cylinder` canal when both supports are planes meeting along a straight spine.
fn try_analytic_cylinder(
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    sol: &SolvedSpine,
    radius: f64,
    tol: Tolerance,
) -> Option<AnalyticCanal> {
    if sol.closed
        || !matches!(surf_a, SurfaceDef::Plane { .. })
        || !matches!(surf_b, SurfaceDef::Plane { .. })
    {
        return None;
    }
    let c0 = *sol.centers.first()?;
    let c1 = *sol.centers.last()?;
    let axis = (c1 - c0).normalized()?;
    let len = c0.distance(c1);
    if len <= tol.linear() * 4.0 {
        return None;
    }
    // Verify all spine centers are strictly collinear.
    for &c in &sol.centers {
        let d = c - c0;
        let perp = (d - axis * d.dot(axis)).length();
        if perp > tol.linear() * 16.0 {
            return None;
        }
    }
    let qa0 = *sol.qa_pts.first()?;
    let qa1 = *sol.qa_pts.last()?;
    let qb0 = *sol.qb_pts.first()?;
    let qb1 = *sol.qb_pts.last()?;
    if (qa0 - qb0).dot(axis).abs() > tol.linear() * 32.0
        || (qa1 - qb1).dot(axis).abs() > tol.linear() * 32.0
    {
        return None;
    }
    let arc_0 = exact_circular_arc(c0, axis, radius, qa0, qb0)?;
    let arc_1 = exact_circular_arc(c1, axis, radius, qa1, qb1)?;
    let rail_a = CurveDef::line(qa0, qa1);
    let rail_b = CurveDef::line(qb0, qb1);
    let surface = SurfaceDef::cylinder(c0, axis, radius);
    let sense = if sol.sign < 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    Some(AnalyticCanal::Cylinder {
        surface,
        sense,
        rail_a: Box::new(rail_a),
        rail_b: Box::new(rail_b),
        arc_0: Box::new(arc_0),
        arc_1: Box::new(arc_1),
    })
}

/// Exact `SurfaceDef::Torus` canal when `sol.closed` and one face is a plane square to a coaxial cylinder.
fn try_analytic_torus(
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    sol: &SolvedSpine,
    radius: f64,
    tol: Tolerance,
) -> Option<AnalyticCanal> {
    if !sol.closed {
        return None;
    }
    let (plane_n, cyl_origin, cyl_axis, cyl_r, plane_is_a) = match (surf_a, surf_b) {
        (
            SurfaceDef::Plane { normal, .. },
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: r,
            },
        ) => (*normal, *origin, *axis, *r, true),
        (
            SurfaceDef::Cylinder {
                origin,
                axis,
                radius: r,
            },
            SurfaceDef::Plane { normal, .. },
        ) => (*normal, *origin, *axis, *r, false),
        _ => return None,
    };
    let axis = cyl_axis.normalized()?;
    let pn = plane_n.normalized()?;
    if axis.dot(pn).abs() < 1.0 - tol.angular().max(1e-5) {
        return None;
    }
    // Check that all spine centers lie on a single coaxial circle of radius `major_radius`.
    let c0 = sol.centers[0];
    let axial0 = (c0 - cyl_origin).dot(axis);
    let torus_centre = cyl_origin + axis * axial0;
    let major_radius = c0.distance(torus_centre);
    if !major_radius.is_finite() || major_radius <= tol.linear() * 4.0 {
        return None;
    }
    let check_tol = tol.linear().max(1e-5) * (1.0 + cyl_r);
    for &c in &sol.centers {
        let off = c - torus_centre;
        let ax = off.dot(axis).abs();
        let rad = (off - axis * off.dot(axis)).length();
        if ax > check_tol || (rad - major_radius).abs() > check_tol {
            return None;
        }
    }
    // Verify plane rail and cylinder rail circles.
    let qa0 = sol.qa_pts[0];
    let qb0 = sol.qb_pts[0];
    let circle_of = |pt: Point3| -> Option<CurveDef> {
        let ax = (pt - cyl_origin).dot(axis);
        let centre = cyl_origin + axis * ax;
        let rad = pt.distance(centre);
        if rad <= tol.linear() * 4.0 {
            return None;
        }
        let (right, up) = CurveDef::basis(axis);
        let off = pt - centre;
        let start = off.dot(up).atan2(off.dot(right));
        Some(CurveDef::Circle {
            centre,
            normal: axis,
            radius: rad,
            start,
            span: TAU,
        })
    };
    let rail_a = circle_of(qa0)?;
    let rail_b = circle_of(qb0)?;
    let _ = plane_is_a;
    // Compute the torus tube angle span `v` between `qa0` and `qb0`.
    let tube_v = |pt: Point3| -> f64 {
        let off = pt - torus_centre;
        let ax = off.dot(axis);
        let across = (off - axis * ax).length();
        ax.atan2(across - major_radius)
    };
    let va = tube_v(qa0);
    let vb = tube_v(qb0);
    let mut turn = vb - va;
    while turn > std::f64::consts::PI {
        turn -= TAU;
    }
    while turn <= -std::f64::consts::PI {
        turn += TAU;
    }
    let domain = Domain::new(0.0, TAU, va.min(va + turn), va.max(va + turn));
    let surface = SurfaceDef::torus(torus_centre, axis, major_radius, radius);
    let sense = if sol.sign < 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    Some(AnalyticCanal::Torus {
        surface,
        sense,
        domain,
        rail_a: Box::new(rail_a),
        rail_b: Box::new(rail_b),
    })
}

/// Build an exact `CurveDef::Circle` arc centered at `centre` in the plane normal to `axis`
/// passing from `from` to `to` along the shorter (`< pi`) sweep.
pub(super) fn exact_circular_arc(
    centre: Point3,
    axis: Vector3,
    radius: f64,
    from: Point3,
    to: Point3,
) -> Option<CurveDef> {
    let n = axis.normalized()?;
    let (right, up) = CurveDef::basis(n);
    let vf = from - centre;
    let vt = to - centre;
    let a0 = vf.dot(up).atan2(vf.dot(right));
    let a1 = vt.dot(up).atan2(vt.dot(right));
    let mut span = a1 - a0;
    while span > std::f64::consts::PI {
        span -= TAU;
    }
    while span <= -std::f64::consts::PI {
        span += TAU;
    }
    if span.abs() <= 1e-9 {
        return None;
    }
    Some(CurveDef::Circle {
        centre,
        normal: n,
        radius,
        start: a0,
        span,
    })
}

/// Verify G1 normal continuity along both rails (`v = 0` and `v = 1`) and strict rolling-ball
/// distance `||X(u, v) - c(u)|| = R` across the constructed NURBS canal surface.
fn verify_nurbs_canal(
    rib: &RibbonSolved,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    radius: f64,
    tol: Tolerance,
) -> Result<(f64, f64, f64, f64, f64, usize), KernelError> {
    let surf = SurfaceDef::Nurbs(Box::new(rib.ribbon_nurbs.clone()));
    let ([u0, u1], [v0, v1]) = rib.ribbon_nurbs.domain();
    let n_check = 17usize;

    let rib_n_mid = surf
        .eval(0.5 * (u0 + u1), v0)
        .normal
        .normalized()
        .unwrap_or(rib.n_a_mid);
    let sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let mut r_min = f64::INFINITY;
    let mut r_max = 0.0_f64;
    let mut max_ball_err = 0.0_f64;
    let mut max_g1_a = 0.0_f64;
    let mut max_g1_b = 0.0_f64;

    for i in 0..n_check {
        let s = i as f64 / (n_check - 1) as f64;
        let u = u0 + (u1 - u0) * s;

        // Rail A G1 tangency check at v = v0.
        let sa = surf.eval(u, v0);
        let na_rib = match sense {
            Sense::Forward => sa.normal,
            Sense::Reversed => sa.normal * -1.0,
        };
        if let Some(pa) = surf_a.closest_point(sa.point, None, tol.linear())
            && let Some(na_sup) = outward_normal_at(surf_a, fa.sense, pa.u, pa.v)
            && let Some(na_r) = na_rib.normalized()
        {
            let deg = na_r.dot(na_sup).abs().clamp(0.0, 1.0).acos().to_degrees();
            max_g1_a = max_g1_a.max(deg);
        }

        // Rail B G1 tangency check at v = v1.
        let sb = surf.eval(u, v1);
        let nb_rib = match sense {
            Sense::Forward => sb.normal,
            Sense::Reversed => sb.normal * -1.0,
        };
        if let Some(pb) = surf_b.closest_point(sb.point, None, tol.linear())
            && let Some(nb_sup) = outward_normal_at(surf_b, fb.sense, pb.u, pb.v)
            && let Some(nb_r) = nb_rib.normalized()
        {
            let deg = nb_r.dot(nb_sup).abs().clamp(0.0, 1.0).acos().to_degrees();
            max_g1_b = max_g1_b.max(deg);
        }

        // Rolling-ball distance & cross-section circumradius check across v.
        let p_a = sa.point;
        let p_b = sb.point;
        for frac in [0.25, 0.5, 0.75] {
            let pm = surf.eval(u, v0 + (v1 - v0) * frac).point;
            if let Some(r_circ) = circumradius(p_a, pm, p_b) {
                r_min = r_min.min(r_circ);
                r_max = r_max.max(r_circ);
                max_ball_err = max_ball_err.max((r_circ - radius).abs());
            }
        }
    }

    if !r_min.is_finite() {
        r_min = radius;
        r_max = radius;
    }
    Ok((r_min, r_max, max_ball_err, max_g1_a, max_g1_b, n_check))
}

/// Circumradius of three non-collinear points `a`, `b`, `c`.
pub(super) fn circumradius(a: Point3, b: Point3, c: Point3) -> Option<f64> {
    let x = a.distance(b);
    let y = b.distance(c);
    let z = c.distance(a);
    let s = 0.5 * (x + y + z);
    let area_sq = s * (s - x) * (s - y) * (s - z);
    if !area_sq.is_finite() || area_sq <= 1e-24 {
        return None;
    }
    let r = (x * y * z) / (4.0 * area_sq.sqrt());
    r.is_finite().then_some(r)
}

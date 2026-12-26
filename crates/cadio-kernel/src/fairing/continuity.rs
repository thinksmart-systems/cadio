//! Pure-Rust G1/G2/G3 surface continuity matching and read-only continuity measurement across
//! analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`) and `NurbsSurface` boundaries.

use cadio_model::{
    CurveDef, FairingBoundaryConstraint, NurbsSurface, Point3, SurfaceBoundarySide,
    SurfaceContinuityOrder, SurfaceDef, Vector3,
};

use crate::error::KernelError;
use crate::nurbs_ops::{
    elevate_surface_degree_u, elevate_surface_degree_v, insert_surface_knot_u,
    insert_surface_knot_v,
};
use crate::surface_eval::SurfaceEval;

use super::{
    SurfaceDerivatives3, basis_row, evaluate_surface_d3, greville_abscissae,
    is_clamped_nurbs_surface, knot_spans, solve_dense_linear,
};

/// Maximum G0 positional gap (mm) considered position-continuous in [`SurfaceMatchReport`].
pub const G0_GAP_THRESHOLD: f64 = 1e-6;
/// Maximum G1 normal angle deviation in degrees (`<= 0.5 deg`).
pub const G1_ANGLE_THRESHOLD_DEG: f64 = 0.5;
/// Maximum G2 relative normal-curvature error (`<= 1%`).
pub const G2_REL_CURVATURE_THRESHOLD: f64 = 0.01;
/// Absolute curvature floor (`1e-4`) used when `|kappa_ref| < 1e-4`.
pub const G2_ABS_CURVATURE_FLOOR: f64 = 1e-4;
/// Maximum G3 relative curvature-derivative error (`<= 2%`).
pub const G3_REL_DERIVATIVE_THRESHOLD: f64 = 0.02;
/// Absolute curvature-derivative floor (`1e-4`) used when `|dkappa/ds_ref| < 1e-4`.
pub const G3_ABS_DERIVATIVE_FLOOR: f64 = 1e-4;

/// Highest continuity order verified across a boundary seam.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum AchievedContinuity {
    None,
    G0,
    G1,
    G2,
    G3,
}

impl AchievedContinuity {
    /// Canonical lowercase label.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::G0 => "g0",
            Self::G1 => "g1",
            Self::G2 => "g2",
            Self::G3 => "g3",
        }
    }

    /// Whether this achieved level satisfies at least `required`.
    pub const fn satisfies(self, required: SurfaceContinuityOrder) -> bool {
        match required {
            SurfaceContinuityOrder::G1 => {
                matches!(self, Self::G1 | Self::G2 | Self::G3)
            }
            SurfaceContinuityOrder::G2 => matches!(self, Self::G2 | Self::G3),
            SurfaceContinuityOrder::G3 => matches!(self, Self::G3),
        }
    }
}

/// Reference surface against which a target NURBS boundary is matched or measured.
#[derive(Clone, Debug, PartialEq)]
pub enum MatchReference {
    /// A NURBS surface matched along `side`.
    Nurbs {
        surface: NurbsSurface,
        side: SurfaceBoundarySide,
    },
    /// An analytic carrier surface (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`).
    Analytic(SurfaceDef),
}

/// Request parameters for [`match_surface_continuity`].
#[derive(Clone, Debug, PartialEq)]
pub struct MatchSurfaceRequest {
    /// Boundary side of the target surface to adjust.
    pub target_side: SurfaceBoundarySide,
    /// Reference analytic or NURBS boundary surface.
    pub reference: MatchReference,
    /// Target geometric continuity order (`G1`, `G2`, or `G3`).
    pub order: SurfaceContinuityOrder,
    /// Continuity constraint preserved on the opposite side of the target surface.
    pub preserve_opposite: FairingBoundaryConstraint,
    /// Maximum allowed initial C0 positional gap along the boundary before refusing (`> 0.0`).
    pub c0_tolerance: f64,
}

/// Quantitative continuity verification report across a surface boundary.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceMatchReport {
    pub achieved_order: AchievedContinuity,
    pub max_position_gap: f64,
    pub max_g1_angle_deg: f64,
    pub max_g2_rel_curvature_err: f64,
    pub max_g2_abs_curvature_err: f64,
    pub max_g3_rel_derivative_err: f64,
    pub max_g3_abs_derivative_err: f64,
    pub sample_count: usize,
    pub g0_pass: bool,
    pub g1_pass: bool,
    pub g2_pass: bool,
    pub g3_pass: bool,
}

/// Output of [`match_surface_continuity`].
#[derive(Clone, Debug, PartialEq)]
pub struct MatchSurfaceResult {
    pub surface: NurbsSurface,
    pub report: SurfaceMatchReport,
}

/// Adjust `target` along `request.target_side` to achieve `G1`, `G2`, or `G3` continuity against
/// `request.reference`, returning the matched surface and its verified [`SurfaceMatchReport`].
pub fn match_surface_continuity(
    target: &NurbsSurface,
    request: &MatchSurfaceRequest,
) -> Result<MatchSurfaceResult, KernelError> {
    target.validate().map_err(|_| KernelError::Degenerate {
        what: "target surface is not a well-formed NURBS surface",
    })?;
    if !is_clamped_nurbs_surface(target) {
        return Err(KernelError::Degenerate {
            what: "match_surface requires clamped u and v knot vectors on the target surface",
        });
    }
    if !request.c0_tolerance.is_finite() || request.c0_tolerance <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "match_surface c0_tolerance must be finite and positive",
        });
    }
    validate_reference(&request.reference)?;
    if let MatchReference::Nurbs { surface, .. } = &request.reference
        && !is_clamped_nurbs_surface(surface)
    {
        return Err(KernelError::Degenerate {
            what: "match_surface requires clamped u and v knot vectors on the reference NURBS surface",
        });
    }

    // Canonicalize so the matched boundary is always LowU (u = u0, moving inward along +u).
    let mut work = orient_side_to_low_u(target, request.target_side);

    // Verify boundary is non-degenerate and within c0_tolerance before modifying control points.
    check_boundary_valid_and_connected(&work, &request.reference, request.c0_tolerance)?;

    // Elevate cross-boundary degree u if needed for requested continuity order.
    let min_deg_u = request.order.min_degree();
    if work.degree_u < min_deg_u {
        work = elevate_surface_degree_u(&work, min_deg_u - work.degree_u)?;
    }

    // Ensure enough u control rows so modified rows `0..=order_index` never overwrite
    // locked opposite-side rows (`preserve_opposite`).
    let order_idx = request.order.order_index();
    let opp_locked = request.preserve_opposite.locked_rings();
    let min_rows = (order_idx + 1) + opp_locked;
    let mut guard = 0usize;
    while work.control.len() < min_rows && guard < 8 {
        let ([u0, u1], _) = work.domain();
        let spans = knot_spans(&work.knots_u, work.degree_u, work.control.len());
        let (sa, sb) = spans.last().copied().unwrap_or((u0, u1));
        let mid = 0.5 * (sa + sb);
        work = insert_surface_knot_u(&work, mid, 1)?;
        guard += 1;
    }
    if work.control.len() < min_rows {
        return Err(KernelError::Degenerate {
            what: "target surface lacks enough u control rows to match while preserving opposite boundary",
        });
    }

    // For G2/G3 against non-planar references, elevate v-degree to at least 3 so boundary curvature
    // profiles can be interpolated accurately.
    let ref_is_plane = matches!(
        request.reference,
        MatchReference::Analytic(SurfaceDef::Plane { .. })
    );
    if !ref_is_plane && request.order >= SurfaceContinuityOrder::G2 && work.degree_v < 3 {
        work = elevate_surface_degree_v(&work, 3 - work.degree_v)?;
    }

    // Solve matching rows with up to 3 rounds of adaptive v-span refinement if curved reference
    // variation between Greville points exceeds quantitative thresholds.
    let mut best_work = work.clone();

    for round in 0..4 {
        let solved = solve_low_u_rows(
            &work,
            &request.reference,
            request.order,
            request.c0_tolerance,
        )?;
        let report = measure_low_u_continuity(&solved, &request.reference, 33, G0_GAP_THRESHOLD)?;
        best_work = solved;
        if report.achieved_order.satisfies(request.order) {
            break;
        }
        if round < 3 {
            // Refine every v-span at its midpoint and re-solve from the refined target.
            let v_spans = knot_spans(&work.knots_v, work.degree_v, work.control[0].len());
            for &(va, vb) in &v_spans {
                let mid = 0.5 * (va + vb);
                work = insert_surface_knot_v(&work, mid, 1)?;
            }
        }
    }

    let restored = restore_low_u_to_side(&best_work, request.target_side);
    let final_report =
        measure_surface_continuity(&restored, request.target_side, &request.reference, 33)?;
    if !final_report.achieved_order.satisfies(request.order) {
        return Err(KernelError::Degenerate {
            what: "surface continuity match could not satisfy requested G1/G2/G3 thresholds",
        });
    }
    Ok(MatchSurfaceResult {
        surface: restored,
        report: final_report,
    })
}

/// Measure exact G0/G1/G2/G3 continuity between `target`'s `target_side` boundary and `reference`
/// across `samples` evenly spaced stations (`>= 2`).
pub fn measure_surface_continuity(
    target: &NurbsSurface,
    target_side: SurfaceBoundarySide,
    reference: &MatchReference,
    samples: usize,
) -> Result<SurfaceMatchReport, KernelError> {
    target.validate().map_err(|_| KernelError::Degenerate {
        what: "target surface is not a well-formed NURBS surface",
    })?;
    if samples < 2 {
        return Err(KernelError::Degenerate {
            what: "continuity measurement requires at least 2 sample stations",
        });
    }
    validate_reference(reference)?;
    let oriented = orient_side_to_low_u(target, target_side);
    measure_low_u_continuity(&oriented, reference, samples, G0_GAP_THRESHOLD)
}

/// Find the closest boundary side pair `(side_a, side_b, gap)` between two NURBS surfaces.
pub fn find_closest_nurbs_sides(
    a: &NurbsSurface,
    b: &NurbsSurface,
) -> (SurfaceBoundarySide, SurfaceBoundarySide, f64) {
    let sides = [
        SurfaceBoundarySide::LowU,
        SurfaceBoundarySide::HighU,
        SurfaceBoundarySide::LowV,
        SurfaceBoundarySide::HighV,
    ];
    let mut best = (
        SurfaceBoundarySide::LowU,
        SurfaceBoundarySide::LowU,
        f64::INFINITY,
    );
    for sa in sides {
        let pa = sample_side_points(a, sa, 5);
        for sb in sides {
            let pb = sample_side_points(b, sb, 5);
            let fwd = pa
                .iter()
                .zip(&pb)
                .map(|(x, y)| x.distance(*y))
                .fold(0.0_f64, f64::max);
            let rev = pa
                .iter()
                .zip(pb.iter().rev())
                .map(|(x, y)| x.distance(*y))
                .fold(0.0_f64, f64::max);
            let gap = fwd.min(rev);
            if gap < best.2 {
                best = (sa, sb, gap);
            }
        }
    }
    best
}

/// Find the boundary side of `a` closest to analytic surface `b`.
pub fn find_closest_side_to_analytic(
    a: &NurbsSurface,
    b: &SurfaceDef,
) -> Result<SurfaceBoundarySide, KernelError> {
    let sides = [
        SurfaceBoundarySide::LowU,
        SurfaceBoundarySide::HighU,
        SurfaceBoundarySide::LowV,
        SurfaceBoundarySide::HighV,
    ];
    let mut best = (SurfaceBoundarySide::LowU, f64::INFINITY);
    for sa in sides {
        let pts = sample_side_points(a, sa, 5);
        let mut worst = 0.0_f64;
        for pt in pts {
            let dist = b
                .closest_point(pt, None, 1e-9)
                .map(|p| p.distance)
                .unwrap_or(f64::INFINITY);
            worst = worst.max(dist);
        }
        if worst < best.1 {
            best = (sa, worst);
        }
    }
    if !best.1.is_finite() {
        return Err(KernelError::Degenerate {
            what: "cannot project target boundary onto analytic reference surface",
        });
    }
    Ok(best.0)
}

fn sample_side_points(s: &NurbsSurface, side: SurfaceBoundarySide, count: usize) -> Vec<Point3> {
    let ([u0, u1], [v0, v1]) = s.domain();
    (0..count)
        .map(|k| {
            let f = k as f64 / (count - 1).max(1) as f64;
            let (u, v) = match side {
                SurfaceBoundarySide::LowU => (u0, v0 + (v1 - v0) * f),
                SurfaceBoundarySide::HighU => (u1, v0 + (v1 - v0) * f),
                SurfaceBoundarySide::LowV => (u0 + (u1 - u0) * f, v0),
                SurfaceBoundarySide::HighV => (u0 + (u1 - u0) * f, v1),
            };
            crate::nurbs::evaluate(s, u, v).0
        })
        .collect()
}

fn validate_reference(reference: &MatchReference) -> Result<(), KernelError> {
    match reference {
        MatchReference::Nurbs { surface, .. } => {
            surface.validate().map_err(|_| KernelError::Degenerate {
                what: "reference NURBS surface is not well-formed",
            })
        }
        MatchReference::Analytic(def) => match def {
            SurfaceDef::Plane { normal, .. } if normal.length() > 1e-12 => Ok(()),
            SurfaceDef::Cylinder { axis, radius, .. }
                if axis.length() > 1e-12 && radius.is_finite() && *radius > 0.0 =>
            {
                Ok(())
            }
            SurfaceDef::Cone { axis, slope, .. }
                if axis.length() > 1e-12 && slope.is_finite() && slope.abs() > 1e-12 =>
            {
                Ok(())
            }
            SurfaceDef::Sphere { radius, .. } if radius.is_finite() && *radius > 0.0 => Ok(()),
            SurfaceDef::Torus {
                axis,
                major_radius,
                minor_radius,
                ..
            } if axis.length() > 1e-12
                && major_radius.is_finite()
                && *major_radius > 0.0
                && minor_radius.is_finite()
                && *minor_radius > 0.0 =>
            {
                Ok(())
            }
            _ => Err(KernelError::Degenerate {
                what: "match reference requires a valid Plane, Cylinder, Cone, Sphere, Torus, or NURBS surface",
            }),
        },
    }
}

fn check_boundary_valid_and_connected(
    work_low_u: &NurbsSurface,
    reference: &MatchReference,
    c0_tolerance: f64,
) -> Result<(), KernelError> {
    let ([u0, _], [v0, v1]) = work_low_u.domain();
    let samples = 17usize;
    let mut arc_len = 0.0;
    let mut prev: Option<Point3> = None;

    for k in 0..samples {
        let v = v0 + (v1 - v0) * (k as f64 / (samples - 1) as f64);
        let d = evaluate_surface_d3(work_low_u, u0, v);
        if let Some(p_prev) = prev {
            arc_len += p_prev.distance(d.point);
        }
        prev = Some(d.point);

        if d.du.length() <= 1e-10 && d.dv.length() <= 1e-10 {
            return Err(KernelError::Degenerate {
                what: "target boundary has collapsed zero-length derivatives",
            });
        }

        let (ref_d, gap) = project_reference_d3(reference, d.point)?;
        if gap > c0_tolerance {
            return Err(KernelError::Degenerate {
                what: "target and reference boundaries are disconnected beyond c0_tolerance",
            });
        }
        if ref_d.normal.length() <= 1e-10 {
            return Err(KernelError::Degenerate {
                what: "reference surface has a singular/degenerate normal along the boundary",
            });
        }
    }

    if arc_len <= 1e-9 {
        return Err(KernelError::Degenerate {
            what: "target boundary edge is collapsed to zero length",
        });
    }
    Ok(())
}

/// Solve rows `0..=order.order_index()` of canonical `LowU` surface `work` via Greville collocation.
fn solve_low_u_rows(
    input: &NurbsSurface,
    reference: &MatchReference,
    order: SurfaceContinuityOrder,
    c0_tolerance: f64,
) -> Result<NurbsSurface, KernelError> {
    let mut work = input.clone();
    let ([u0, _], [v0, v1]) = work.domain();
    let p = work.degree_u;
    let q = work.degree_v;
    let nv = work.control[0].len();
    let order_idx = order.order_index();

    let v_grev: Vec<f64> = greville_abscissae(&work.knots_v, q)
        .into_iter()
        .map(|v| v.clamp(v0, v1))
        .collect();
    let collocation: Vec<Vec<f64>> = v_grev
        .iter()
        .map(|&v| basis_row(&work.knots_v, q, nv, v))
        .collect();

    // Match row 1..=order_idx weights to row 0 weights so W_u = W_uu = W_uuu = 0 identically on u = u0.
    let row0_weights = work.weights[0].clone();
    for r in 1..=order_idx {
        work.weights[r] = row0_weights.clone();
    }

    // Establish one consistent reference normal sign across the entire seam at the midpoint.
    let v_mid = 0.5 * (v0 + v1);
    let mid_s = evaluate_surface_d3(&work, u0, v_mid);
    let (mid_r, _) = project_reference_d3(reference, mid_s.point)?;
    let normal_sign = if mid_s.normal.length() > 1e-10 && mid_s.normal.dot(mid_r.normal) < 0.0 {
        -1.0
    } else {
        1.0
    };

    // Knot spacing factors at u = u0 (clamped knot vector).
    let d1_u = work.knots_u[p + 1] - u0;
    let d2_u = work.knots_u[p + 2] - u0;
    let d3_u = if order_idx >= 3 {
        work.knots_u[p + 3] - u0
    } else {
        0.0
    };
    if d1_u <= 1e-14 || (order_idx >= 2 && d2_u <= 1e-14) || (order_idx >= 3 && d3_u <= 1e-14) {
        return Err(KernelError::Degenerate {
            what: "target surface u-knot vector has zero width at boundary span",
        });
    }

    // Helper: evaluate homogeneous weight W_0(v) along row 0.
    let eval_w0 = |v: f64| -> f64 {
        let brow = basis_row(&work.knots_v, q, nv, v);
        brow.iter().zip(&row0_weights).map(|(&b, &w)| b * w).sum()
    };

    // Snapshot original cross-boundary derivatives at Greville stations so tangent lengths and
    // tangential accelerations stay natural.
    let orig_samples: Vec<SurfaceDerivatives3> = v_grev
        .iter()
        .map(|&v| evaluate_surface_d3(&work, u0, v))
        .collect();

    // --- Row 0 (C0 exact boundary snap) ---
    let mut rhs_a0 = Vec::with_capacity(nv);
    let mut ref_at_grev = Vec::with_capacity(nv);
    for &v in &v_grev {
        let s = evaluate_surface_d3(&work, u0, v);
        let (r_d, gap) = project_reference_d3(reference, s.point)?;
        if gap > c0_tolerance * 10.0 + 1e-6 {
            return Err(KernelError::Degenerate {
                what: "target boundary diverged from reference during C0 projection",
            });
        }
        let w0 = eval_w0(v);
        rhs_a0.push([r_d.point.x * w0, r_d.point.y * w0, r_d.point.z * w0]);
        ref_at_grev.push(r_d);
    }
    let solved_a0 =
        solve_dense_linear(collocation.clone(), rhs_a0).ok_or(KernelError::Degenerate {
            what: "singular Greville collocation system for row 0",
        })?;
    for j in 0..nv {
        let w = row0_weights[j];
        work.control[0][j] = Point3::new(
            solved_a0[j][0] / w,
            solved_a0[j][1] / w,
            solved_a0[j][2] / w,
        );
    }

    // --- Row 1 (G1 tangent-plane alignment) ---
    let mut rhs_a1 = Vec::with_capacity(nv);
    for (k, &v) in v_grev.iter().enumerate() {
        let s_now = evaluate_surface_d3(&work, u0, v);
        let s_orig = orig_samples[k];
        let r_d = ref_at_grev[k];
        let n_ref = r_d.normal * normal_sign;
        let orig_du = s_orig.du;
        let orig_len = orig_du.length().max(1e-6);
        let proj = orig_du - n_ref * orig_du.dot(n_ref);
        let du_dir = proj
            .normalized()
            .or_else(|| {
                let mut fallback = n_ref.cross(s_now.dv).normalized()?;
                if fallback.dot(orig_du) < 0.0 {
                    fallback = fallback * -1.0;
                }
                Some(fallback)
            })
            .ok_or(KernelError::Degenerate {
                what: "degenerate cross-boundary tangent direction during G1 match",
            })?;
        let du_star = du_dir * orig_len;
        let w0 = eval_w0(v);
        let a0 = Vector3::from(s_now.point) * w0;
        let a1 = a0 + du_star * (w0 * d1_u / p as f64);
        rhs_a1.push([a1.x, a1.y, a1.z]);
    }
    let solved_a1 =
        solve_dense_linear(collocation.clone(), rhs_a1).ok_or(KernelError::Degenerate {
            what: "singular Greville collocation system for row 1",
        })?;
    for j in 0..nv {
        let w = row0_weights[j];
        work.control[1][j] = Point3::new(
            solved_a1[j][0] / w,
            solved_a1[j][1] / w,
            solved_a1[j][2] / w,
        );
    }

    if order_idx < 2 {
        return Ok(work);
    }

    // --- Row 2 (G2 normal curvature matching) ---
    let mut rhs_a2 = Vec::with_capacity(nv);
    for (k, &v) in v_grev.iter().enumerate() {
        let s_now = evaluate_surface_d3(&work, u0, v);
        let s_orig = orig_samples[k];
        let r_d = ref_at_grev[k];
        let n_ref = r_d.normal * normal_sign;
        let speed = s_now.du.length();
        let Some(e_hat) = s_now.du.normalized() else {
            return Err(KernelError::Degenerate {
                what: "zero cross-boundary speed during G2 match",
            });
        };
        let (kappa_ref, _) = directional_curvature_and_rate(&r_d, n_ref, e_hat)?;
        // Preserve tangential component of original S_uu while enforcing exact normal curvature.
        let tang_duu = s_orig.duu - n_ref * s_orig.duu.dot(n_ref);
        let duu_star = tang_duu + n_ref * (speed * speed * kappa_ref);

        let w0 = eval_w0(v);
        let a0 = Vector3::from(s_now.point) * w0;
        let d1_0 = s_now.du * w0;
        let a1 = a0 + d1_0 * (d1_u / p as f64);
        let d1_1 = d1_0 + duu_star * (w0 * d1_u / (p - 1) as f64);
        let a2 = a1 + d1_1 * (d2_u / p as f64);
        rhs_a2.push([a2.x, a2.y, a2.z]);
    }
    let solved_a2 =
        solve_dense_linear(collocation.clone(), rhs_a2).ok_or(KernelError::Degenerate {
            what: "singular Greville collocation system for row 2",
        })?;
    for j in 0..nv {
        let w = row0_weights[j];
        work.control[2][j] = Point3::new(
            solved_a2[j][0] / w,
            solved_a2[j][1] / w,
            solved_a2[j][2] / w,
        );
    }

    if order_idx < 3 {
        return Ok(work);
    }

    // --- Row 3 (G3 curvature-derivative matching) ---
    let mut rhs_a3 = Vec::with_capacity(nv);
    for (k, &v) in v_grev.iter().enumerate() {
        let s_now = evaluate_surface_d3(&work, u0, v);
        let s_orig = orig_samples[k];
        let r_d = ref_at_grev[k];
        let n_ref = r_d.normal * normal_sign;
        let speed = s_now.du.length();
        let Some(e_hat) = s_now.du.normalized() else {
            return Err(KernelError::Degenerate {
                what: "zero cross-boundary speed during G3 match",
            });
        };
        let (_, dkappa_ds_ref) = directional_curvature_and_rate(&r_d, n_ref, e_hat)?;

        // Compute target geodesic Christoffel acceleration (u_ddot, v_ddot) for u_dot = 1/speed, v_dot = 0.
        let u_dot = 1.0 / speed;
        let a2_target = s_now.duu * (u_dot * u_dot);
        let (u_ddot, v_ddot) = solve_first_form_2x2(s_now.du, s_now.dv, a2_target * -1.0)?;
        let extra =
            n_ref.dot(s_now.duu * (3.0 * u_ddot * u_dot) + s_now.duv * (3.0 * u_dot * v_ddot));
        let req_normal_duuu = speed.powi(3) * (dkappa_ds_ref - extra);

        let tang_duuu = s_orig.duuu - n_ref * s_orig.duuu.dot(n_ref);
        let duuu_star = tang_duuu + n_ref * req_normal_duuu;

        let w0 = eval_w0(v);
        let a0 = Vector3::from(s_now.point) * w0;
        let d1_0 = s_now.du * w0;
        let d2_0 = s_now.duu * w0;
        let a1 = a0 + d1_0 * (d1_u / p as f64);
        let d1_1 = d1_0 + d2_0 * (d1_u / (p - 1) as f64);
        let a2 = a1 + d1_1 * (d2_u / p as f64);
        let d2_1 = d2_0 + duuu_star * (w0 * d1_u / (p - 2) as f64);
        let d1_2 = d1_1 + d2_1 * (d2_u / (p - 1) as f64);
        let a3 = a2 + d1_2 * (d3_u / p as f64);
        rhs_a3.push([a3.x, a3.y, a3.z]);
    }
    let solved_a3 = solve_dense_linear(collocation, rhs_a3).ok_or(KernelError::Degenerate {
        what: "singular Greville collocation system for row 3",
    })?;
    for j in 0..nv {
        let w = row0_weights[j];
        work.control[3][j] = Point3::new(
            solved_a3[j][0] / w,
            solved_a3[j][1] / w,
            solved_a3[j][2] / w,
        );
    }

    Ok(work)
}

/// Measure G0/G1/G2/G3 continuity along `LowU` of `work` against `reference`.
fn measure_low_u_continuity(
    work: &NurbsSurface,
    reference: &MatchReference,
    samples: usize,
    g0_tol: f64,
) -> Result<SurfaceMatchReport, KernelError> {
    let ([u0, _], [v0, v1]) = work.domain();
    let v_mid = 0.5 * (v0 + v1);
    let mid_s = evaluate_surface_d3(work, u0, v_mid);
    let (mid_r, _) = project_reference_d3(reference, mid_s.point)?;
    let normal_sign = if mid_s.normal.length() > 1e-10 && mid_s.normal.dot(mid_r.normal) < 0.0 {
        -1.0
    } else {
        1.0
    };

    let mut max_gap = 0.0_f64;
    let mut max_g1_deg = 0.0_f64;
    let mut max_g2_rel = 0.0_f64;
    let mut max_g2_abs = 0.0_f64;
    let mut max_g3_rel = 0.0_f64;
    let mut max_g3_abs = 0.0_f64;
    let mut g2_all_pass = true;
    let mut g3_all_pass = true;

    for k in 0..samples {
        let v = v0 + (v1 - v0) * (k as f64 / (samples - 1) as f64);
        let s_d = evaluate_surface_d3(work, u0, v);
        let (r_d, gap) = project_reference_d3(reference, s_d.point)?;
        max_gap = max_gap.max(gap);

        let n_s = s_d.normal;
        let n_r = r_d.normal * normal_sign;
        if n_s.length() <= 1e-10 || n_r.length() <= 1e-10 {
            return Err(KernelError::Degenerate {
                what: "degenerate surface normal encountered during continuity measurement",
            });
        }
        let cos_angle = n_s.dot(n_r).clamp(-1.0, 1.0);
        let angle_deg = cos_angle.acos().to_degrees();
        max_g1_deg = max_g1_deg.max(angle_deg);

        let Some(e_s) = s_d.du.normalized() else {
            return Err(KernelError::Degenerate {
                what: "zero cross-boundary derivative on target surface",
            });
        };
        // Project e_s into reference tangent plane for directional curvature comparison.
        let e_r = (e_s - n_r * e_s.dot(n_r)).normalized().unwrap_or(e_s);

        let (k_s, dk_s) = directional_curvature_and_rate(&s_d, n_s, e_s)?;
        let (k_r, dk_r) = directional_curvature_and_rate(&r_d, n_r, e_r)?;

        let k_abs = (k_s - k_r).abs();
        let k_rel = if k_r.abs() >= G2_ABS_CURVATURE_FLOOR {
            k_abs / k_r.abs()
        } else {
            k_abs
        };
        max_g2_abs = max_g2_abs.max(k_abs);
        max_g2_rel = max_g2_rel.max(k_rel);
        if k_r.abs() >= G2_ABS_CURVATURE_FLOOR {
            if k_rel > G2_REL_CURVATURE_THRESHOLD {
                g2_all_pass = false;
            }
        } else if k_abs > G2_ABS_CURVATURE_FLOOR {
            g2_all_pass = false;
        }

        let dk_abs = (dk_s - dk_r).abs();
        let dk_rel = if dk_r.abs() >= G3_ABS_DERIVATIVE_FLOOR {
            dk_abs / dk_r.abs()
        } else {
            dk_abs
        };
        max_g3_abs = max_g3_abs.max(dk_abs);
        max_g3_rel = max_g3_rel.max(dk_rel);
        if dk_r.abs() >= G3_ABS_DERIVATIVE_FLOOR {
            if dk_rel > G3_REL_DERIVATIVE_THRESHOLD {
                g3_all_pass = false;
            }
        } else if dk_abs > G3_ABS_DERIVATIVE_FLOOR {
            g3_all_pass = false;
        }
    }

    let g0_pass = max_gap <= g0_tol;
    let g1_pass = g0_pass && max_g1_deg <= G1_ANGLE_THRESHOLD_DEG;
    let g2_pass = g1_pass && g2_all_pass;
    let g3_pass = g2_pass && g3_all_pass;
    let achieved_order = if g3_pass {
        AchievedContinuity::G3
    } else if g2_pass {
        AchievedContinuity::G2
    } else if g1_pass {
        AchievedContinuity::G1
    } else if g0_pass {
        AchievedContinuity::G0
    } else {
        AchievedContinuity::None
    };

    Ok(SurfaceMatchReport {
        achieved_order,
        max_position_gap: max_gap,
        max_g1_angle_deg: max_g1_deg,
        max_g2_rel_curvature_err: max_g2_rel,
        max_g2_abs_curvature_err: max_g2_abs,
        max_g3_rel_derivative_err: max_g3_rel,
        max_g3_abs_derivative_err: max_g3_abs,
        sample_count: samples,
        g0_pass,
        g1_pass,
        g2_pass,
        g3_pass,
    })
}

/// Exact normal curvature `kappa_n` and arc-length geodesic curvature rate `d(kappa_n)/ds`
/// along unit tangent direction `dir_unit` on a surface with unit normal `normal`.
pub(crate) fn directional_curvature_and_rate(
    d: &SurfaceDerivatives3,
    normal: Vector3,
    dir_unit: Vector3,
) -> Result<(f64, f64), KernelError> {
    let (u_dot, v_dot) = solve_first_form_2x2(d.du, d.dv, dir_unit)?;
    let a2 = d.duu * (u_dot * u_dot) + d.duv * (2.0 * u_dot * v_dot) + d.dvv * (v_dot * v_dot);
    let kappa_n = normal.dot(a2);

    // Geodesic condition: tangential component of alpha''(0) vanishes.
    let (u_ddot, v_ddot) = solve_first_form_2x2(d.du, d.dv, a2 * -1.0)?;
    let a3 = d.duu * (3.0 * u_ddot * u_dot)
        + d.duv * (3.0 * (u_ddot * v_dot + u_dot * v_ddot))
        + d.dvv * (3.0 * v_ddot * v_dot)
        + d.duuu * u_dot.powi(3)
        + d.duuv * (3.0 * u_dot * u_dot * v_dot)
        + d.duvv * (3.0 * u_dot * v_dot * v_dot)
        + d.dvvv * v_dot.powi(3);
    let dkappa_ds = normal.dot(a3);
    Ok((kappa_n, dkappa_ds))
}

/// Solve `u_coeff * du + v_coeff * dv = proj_T(rhs)` via the 2x2 first fundamental form.
fn solve_first_form_2x2(du: Vector3, dv: Vector3, rhs: Vector3) -> Result<(f64, f64), KernelError> {
    let e = du.dot(du);
    let f = du.dot(dv);
    let g = dv.dot(dv);
    let det = e * g - f * f;
    if !det.is_finite() || det.abs() <= 1e-20 {
        return Err(KernelError::Degenerate {
            what: "singular surface first fundamental form at boundary",
        });
    }
    let b0 = rhs.dot(du);
    let b1 = rhs.dot(dv);
    Ok(((b0 * g - b1 * f) / det, (e * b1 - f * b0) / det))
}

/// Project `point` onto `reference` and return `(SurfaceDerivatives3, distance)`.
fn project_reference_d3(
    reference: &MatchReference,
    point: Point3,
) -> Result<(SurfaceDerivatives3, f64), KernelError> {
    match reference {
        MatchReference::Analytic(def) => {
            let proj = def
                .closest_point(point, None, 1e-11)
                .ok_or(KernelError::Degenerate {
                    what: "failed to project boundary point onto analytic reference",
                })?;
            let d = surface_def_d3(def, proj.u, proj.v)?;
            Ok((d, proj.distance))
        }
        MatchReference::Nurbs { surface, side } => {
            let (u, v, dist) = project_onto_nurbs_side(surface, *side, point);
            let d = evaluate_surface_d3(surface, u, v);
            Ok((d, dist))
        }
    }
}

/// Project `point` onto the 1D boundary curve of `surface` on `side`, returning `(u, v, dist)`.
fn project_onto_nurbs_side(
    surface: &NurbsSurface,
    side: SurfaceBoundarySide,
    point: Point3,
) -> (f64, f64, f64) {
    let ([u0, u1], [v0, v1]) = surface.domain();
    let (low, high) = match side {
        SurfaceBoundarySide::LowU | SurfaceBoundarySide::HighU => (v0, v1),
        SurfaceBoundarySide::LowV | SurfaceBoundarySide::HighV => (u0, u1),
    };
    let eval_at = |t: f64| -> (f64, f64, Point3, Vector3) {
        let t = t.clamp(low, high);
        let (u, v) = match side {
            SurfaceBoundarySide::LowU => (u0, t),
            SurfaceBoundarySide::HighU => (u1, t),
            SurfaceBoundarySide::LowV => (t, v0),
            SurfaceBoundarySide::HighV => (t, v1),
        };
        let (pt, du, dv) = crate::nurbs::evaluate(surface, u, v);
        let dt = match side {
            SurfaceBoundarySide::LowU | SurfaceBoundarySide::HighU => dv,
            SurfaceBoundarySide::LowV | SurfaceBoundarySide::HighV => du,
        };
        (u, v, pt, dt)
    };

    const COARSE: usize = 32;
    let mut best_t = low;
    let mut best_d = f64::INFINITY;
    for k in 0..=COARSE {
        let t = low + (high - low) * (k as f64 / COARSE as f64);
        let (_, _, pt, _) = eval_at(t);
        let d = pt.distance(point);
        if d < best_d {
            best_d = d;
            best_t = t;
        }
    }

    // Damped Gauss-Newton refinement along the 1D boundary curve.
    let mut t = best_t;
    for _ in 0..24 {
        let (_, _, pt, dt) = eval_at(t);
        let diff = Vector3::from(pt) - Vector3::from(point);
        let denom = dt.dot(dt);
        if denom <= 1e-24 {
            break;
        }
        let step = -diff.dot(dt) / denom;
        let next_t = (t + step).clamp(low, high);
        let (_, _, next_pt, _) = eval_at(next_t);
        let next_d = next_pt.distance(point);
        if next_d < best_d {
            best_d = next_d;
            best_t = next_t;
        }
        if (next_t - t).abs() <= 1e-14 {
            break;
        }
        t = next_t;
    }

    let (u, v, pt, _) = eval_at(best_t);
    (u, v, pt.distance(point))
}

/// Exact 3rd-order derivatives for analytic (`Plane`, `Cylinder`, `Cone`, `Sphere`, `Torus`)
/// and `Nurbs` [`SurfaceDef`]s.
pub(crate) fn surface_def_d3(
    surface: &SurfaceDef,
    u: f64,
    v: f64,
) -> Result<SurfaceDerivatives3, KernelError> {
    let unit = |vec: Vector3| vec.normalized().unwrap_or(Vector3::ZERO);
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = unit(*normal);
            let (right, up) = CurveDef::basis(n);
            Ok(SurfaceDerivatives3 {
                point: *origin + right * u + up * v,
                du: right,
                dv: up,
                duu: Vector3::ZERO,
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                duuu: Vector3::ZERO,
                duuv: Vector3::ZERO,
                duvv: Vector3::ZERO,
                dvvv: Vector3::ZERO,
                normal: right.cross(up).normalized().unwrap_or(n),
            })
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tang = up * cos_u - right * sin_u;
            let du = tang * *radius;
            let dv = axis;
            Ok(SurfaceDerivatives3 {
                point: *origin + radial * *radius + axis * v,
                du,
                dv,
                duu: radial * (-*radius),
                duv: Vector3::ZERO,
                dvv: Vector3::ZERO,
                duuu: tang * (-*radius),
                duuv: Vector3::ZERO,
                duvv: Vector3::ZERO,
                dvvv: Vector3::ZERO,
                normal: unit(du.cross(dv)),
            })
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tang = up * cos_u - right * sin_u;
            let du = tang * (*slope * v);
            let dv = axis + radial * *slope;
            Ok(SurfaceDerivatives3 {
                point: *apex + axis * v + radial * (*slope * v),
                du,
                dv,
                duu: radial * (-*slope * v),
                duv: tang * *slope,
                dvv: Vector3::ZERO,
                duuu: tang * (-*slope * v),
                duuv: radial * (-*slope),
                duvv: Vector3::ZERO,
                dvvv: Vector3::ZERO,
                normal: unit(du.cross(dv)),
            })
        }
        SurfaceDef::Sphere { centre, radius } => {
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = Vector3::new(cos_v * cos_u, cos_v * sin_u, sin_v);
            let e_u = Vector3::new(-sin_u, cos_u, 0.0);
            let e_xy = Vector3::new(cos_u, sin_u, 0.0);
            let e_v = Vector3::new(-sin_v * cos_u, -sin_v * sin_u, cos_v);
            let du = e_u * (*radius * cos_v);
            let dv = e_v * *radius;
            Ok(SurfaceDerivatives3 {
                point: *centre + radial * *radius,
                du,
                dv,
                duu: e_xy * (-*radius * cos_v),
                duv: e_u * (-*radius * sin_v),
                dvv: radial * (-*radius),
                duuu: e_u * (-*radius * cos_v),
                duuv: e_xy * (*radius * sin_v),
                duvv: e_u * (-*radius * cos_v),
                dvvv: e_v * (-*radius),
                normal: unit(du.cross(dv)),
            })
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let axis = unit(*axis);
            let (right, up) = CurveDef::basis(axis);
            let (sin_u, cos_u) = u.sin_cos();
            let (sin_v, cos_v) = v.sin_cos();
            let radial = right * cos_u + up * sin_u;
            let tang = up * cos_u - right * sin_u;
            let ring = *major_radius + *minor_radius * cos_v;
            let tube_v = axis * cos_v - radial * sin_v;
            let tube_vv = axis * (-sin_v) - radial * cos_v;
            let du = tang * ring;
            let dv = tube_v * *minor_radius;
            Ok(SurfaceDerivatives3 {
                point: *centre + radial * ring + axis * (*minor_radius * sin_v),
                du,
                dv,
                duu: radial * (-ring),
                duv: tang * (-*minor_radius * sin_v),
                dvv: tube_vv * *minor_radius,
                duuu: tang * (-ring),
                duuv: radial * (*minor_radius * sin_v),
                duvv: tang * (-*minor_radius * cos_v),
                dvvv: tube_v * (-*minor_radius),
                normal: unit(du.cross(dv)),
            })
        }
        SurfaceDef::Nurbs(ns) => Ok(evaluate_surface_d3(ns, u, v)),
        _ => Err(KernelError::Degenerate {
            what: "exact 3rd-order surface continuity supports Plane, Cylinder, Cone, Sphere, Torus, and NURBS",
        }),
    }
}

/// Re-index/transpose `s` so `side` becomes `LowU` (`u = u_min`, inward along `+u`).
pub(super) fn orient_side_to_low_u(s: &NurbsSurface, side: SurfaceBoundarySide) -> NurbsSurface {
    match side {
        SurfaceBoundarySide::LowU => s.clone(),
        SurfaceBoundarySide::HighU => reverse_u(s),
        SurfaceBoundarySide::LowV => transpose_uv(s),
        SurfaceBoundarySide::HighV => reverse_u(&transpose_uv(s)),
    }
}

/// Inverse of [`orient_side_to_low_u`].
pub(super) fn restore_low_u_to_side(s: &NurbsSurface, side: SurfaceBoundarySide) -> NurbsSurface {
    match side {
        SurfaceBoundarySide::LowU => s.clone(),
        SurfaceBoundarySide::HighU => reverse_u(s),
        SurfaceBoundarySide::LowV => transpose_uv(s),
        SurfaceBoundarySide::HighV => transpose_uv(&reverse_u(s)),
    }
}

fn reverse_u(s: &NurbsSurface) -> NurbsSurface {
    let ([u0, u1], _) = s.domain();
    let mut control = s.control.clone();
    control.reverse();
    let mut weights = s.weights.clone();
    weights.reverse();
    let knots_u: Vec<f64> = s
        .knots_u
        .iter()
        .rev()
        .map(|&k| {
            if k == u1 {
                u0
            } else if k == u0 {
                u1
            } else {
                u0 + u1 - k
            }
        })
        .collect();
    NurbsSurface {
        degree_u: s.degree_u,
        degree_v: s.degree_v,
        control,
        weights,
        knots_u,
        knots_v: s.knots_v.clone(),
    }
}

fn transpose_uv(s: &NurbsSurface) -> NurbsSurface {
    let nu = s.control.len();
    let nv = s.control[0].len();
    let control = (0..nv)
        .map(|j| (0..nu).map(|i| s.control[i][j]).collect())
        .collect();
    let weights = (0..nv)
        .map(|j| (0..nu).map(|i| s.weights[i][j]).collect())
        .collect();
    NurbsSurface {
        degree_u: s.degree_v,
        degree_v: s.degree_u,
        control,
        weights,
        knots_u: s.knots_v.clone(),
        knots_v: s.knots_u.clone(),
    }
}

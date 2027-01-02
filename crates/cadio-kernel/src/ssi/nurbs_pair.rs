//! General NURBS–NURBS surface–surface intersection:
//! - Control-net validation and fold/self-intersection rejection
//! - Dual-tree recursive Bezier/knot-span bounding-box subdivision seeding
//! - 4-variable damped Levenberg–Marquardt seed refinement
//! - Singular surface-patch tangent overlap detection and explicit refusal
//! - Curvature-adaptive bidirectional marching with damped 3×3 boundary-constrained Newton landing
//!   and periodic NURBS seam handling
//! - Adaptive synchronized chord-length fitting of 3D `NurbsCurve` and paired `PCurve::Nurbs2`

use cadio_model::{
    CurveDef, Domain, NurbsCurve, NurbsCurve2, NurbsSurface, PCurve, Point2, Point3, SurfaceDef,
    Tolerance, Vector3,
};

use super::fit::on_patch;
use super::march::surface_rates;
use super::tangency::{
    TangencyKind, classify_tangent_point, evaluate_d2, parabolic_line_trace, tangent_loop_center,
};
use super::*;
use crate::surface_eval::{SurfaceEval, SurfaceSample};

const MAX_SUBDIV_DEPTH: usize = 6;
const MAX_SUBDIV_VISITS: usize = 4096;
const MAX_MARCH_STEPS: usize = 20_000;
const MAX_FIT_ANCHORS: usize = 4096;

mod march;
mod subdivide;

use march::{fit_nurbs_branch, march_nurbs_branch, mark_covered_seeds, split_trace_at_nurbs_seams};
use subdivide::{clip_nurbs_to_domain, control_net_aabb, dual_tree_seeds};

/// Entry point for general NURBS–NURBS surface–surface intersection.
#[allow(clippy::too_many_arguments)]
pub(super) fn intersect_nurbs_pair(
    surf_a: &SurfaceDef,
    patch_a: &NurbsSurface,
    domain_a: Domain,
    surf_b: &SurfaceDef,
    patch_b: &NurbsSurface,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Result<SsiOutcome, SsiError> {
    validate_nurbs_patch(patch_a, domain_a, tolerance)?;
    validate_nurbs_patch(patch_b, domain_b, tolerance)?;

    // Fast flat-plane coincidence/disjointness check when both NURBS patches are planar.
    if let Some(outcome) = check_planar_nurbs_pair(
        surf_a, patch_a, domain_a, surf_b, patch_b, domain_b, tolerance,
    ) {
        return Ok(outcome);
    }

    let scale = model_scale(surf_a, domain_a, surf_b, domain_b)?;
    let clipped_a = clip_nurbs_to_domain(patch_a, domain_a);
    let clipped_b = clip_nurbs_to_domain(patch_b, domain_b);

    let box_a = control_net_aabb(&clipped_a).expanded(tolerance.linear() * 4.0);
    let box_b = control_net_aabb(&clipped_b).expanded(tolerance.linear() * 4.0);
    if !box_a.intersects(&box_b) {
        return Ok(SsiOutcome::Disjoint);
    }

    let period_a = nurbs_periods(patch_a, tolerance);
    let period_b = nurbs_periods(patch_b, tolerance);

    // Check for singular 2D curved surface-patch tangent overlap before marching.
    if has_singular_surface_overlap(
        surf_a, patch_a, domain_a, period_a, surf_b, patch_b, domain_b, period_b, tolerance, scale,
    ) {
        return Err(SsiError::DegenerateSurface(
            "singular NURBS surface-patch tangent overlap",
        ));
    }

    let (seeds, overlap_points) = dual_tree_seeds(
        surf_a, &clipped_a, domain_a, period_a, surf_b, &clipped_b, domain_b, period_b, tolerance,
        scale,
    );

    if has_non_collinear_tangent_overlap(&overlap_points, tolerance, scale) {
        return Err(SsiError::DegenerateSurface(
            "singular NURBS surface-patch tangent overlap",
        ));
    }

    let mut used = vec![false; seeds.len()];
    let mut branches = Vec::new();
    let mut tangent_outcome: Option<SsiOutcome> = None;

    for (index, seed) in seeds.iter().enumerate() {
        if used[index] {
            continue;
        }
        used[index] = true;

        let initial_directions: Vec<Option<Vector3>> = if nurbs_tangent(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, *seed, tolerance,
        )
        .is_some()
        {
            vec![None]
        } else {
            let folded = fold_nurbs_params(*seed, domain_a, period_a, domain_b, period_b);
            match classify_tangent_point(surf_a, surf_b, folded, tolerance) {
                Some(TangencyKind::Hyperbolic {
                    directions: [v_plus, v_minus],
                }) => vec![Some(v_plus), Some(v_minus)],
                Some(TangencyKind::Elliptic { point, normal }) => {
                    if tangent_outcome.is_none()
                        && on_patch(surf_a, domain_a, point, tolerance.linear())
                        && on_patch(surf_b, domain_b, point, tolerance.linear())
                    {
                        tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                    }
                    Vec::new()
                }
                Some(TangencyKind::Parabolic { point, direction }) => {
                    if tangent_outcome.is_none()
                        && on_patch(surf_a, domain_a, point, tolerance.linear())
                        && on_patch(surf_b, domain_b, point, tolerance.linear())
                    {
                        tangent_outcome = Some(SsiOutcome::TangentLine {
                            origin: point,
                            direction,
                        });
                    }
                    vec![Some(direction)]
                }
                None => vec![None],
            }
        };

        for initial in initial_directions {
            let trace = march_nurbs_branch(
                surf_a, domain_a, period_a, surf_b, domain_b, period_b, *seed, initial, tolerance,
                scale,
            )?;
            if trace.samples.len() < 2
                || (trace.samples.len() == 2
                    && (trace.closed
                        || trace.samples[0].point.distance(trace.samples[1].point)
                            <= tolerance.linear()))
            {
                continue;
            }
            if trace.closed
                && let Some(kind) = tangent_loop_center(surf_a, surf_b, &trace, tolerance)
            {
                if tangent_outcome.is_none() {
                    match kind {
                        TangencyKind::Elliptic { point, normal } => {
                            if on_patch(surf_a, domain_a, point, tolerance.linear())
                                && on_patch(surf_b, domain_b, point, tolerance.linear())
                            {
                                tangent_outcome = Some(SsiOutcome::TangentPoint { point, normal });
                            }
                        }
                        TangencyKind::Parabolic { point, direction } => {
                            if on_patch(surf_a, domain_a, point, tolerance.linear())
                                && on_patch(surf_b, domain_b, point, tolerance.linear())
                            {
                                tangent_outcome = Some(SsiOutcome::TangentLine {
                                    origin: point,
                                    direction,
                                });
                            }
                        }
                        TangencyKind::Hyperbolic { .. } => {}
                    }
                }
                mark_covered_seeds(
                    &trace, &seeds, &mut used, surf_a, domain_a, period_a, surf_b, domain_b,
                    period_b, tolerance, scale,
                );
                continue;
            }
            if !trace.closed
                && let Some(TangencyKind::Parabolic { point, direction }) =
                    parabolic_line_trace(surf_a, surf_b, &trace, tolerance)
            {
                if tangent_outcome.is_none()
                    && on_patch(surf_a, domain_a, point, tolerance.linear())
                    && on_patch(surf_b, domain_b, point, tolerance.linear())
                {
                    tangent_outcome = Some(SsiOutcome::TangentLine {
                        origin: point,
                        direction,
                    });
                }
                mark_covered_seeds(
                    &trace, &seeds, &mut used, surf_a, domain_a, period_a, surf_b, domain_b,
                    period_b, tolerance, scale,
                );
                continue;
            }

            mark_covered_seeds(
                &trace, &seeds, &mut used, surf_a, domain_a, period_a, surf_b, domain_b, period_b,
                tolerance, scale,
            );

            // Split traces that cross a periodic NURBS seam so every emitted PCurve::Nurbs2 stays
            // strictly inside the clamped NURBS evaluation domain.
            let pieces = split_trace_at_nurbs_seams(
                trace, surf_a, domain_a, period_a, surf_b, domain_b, period_b, tolerance,
            );
            for piece in pieces {
                if piece.samples.len() < 2 {
                    continue;
                }
                if !piece.closed
                    && piece.samples[0]
                        .point
                        .distance(piece.samples[piece.samples.len() - 1].point)
                        <= tolerance.linear()
                    && piece.samples.len() == 2
                {
                    continue;
                }
                let branch = fit_nurbs_branch(
                    &piece, surf_a, domain_a, period_a, surf_b, domain_b, period_b, tolerance,
                )?;
                branches.push(branch);
            }
        }
    }

    if branches.is_empty() {
        if let Some(outcome) = tangent_outcome {
            return Ok(outcome);
        }
        return Ok(SsiOutcome::Disjoint);
    }

    branches.sort_by(|left, right| {
        compare_points(left.curve_3d.point_at(0.0), right.curve_3d.point_at(0.0))
    });
    Ok(SsiOutcome::Transverse { branches })
}

// ---------------------------------------------------------------------------------------------
// Patch validation & fold / overlap detection
// ---------------------------------------------------------------------------------------------

fn validate_nurbs_patch(
    patch: &NurbsSurface,
    domain: Domain,
    _tolerance: Tolerance,
) -> Result<(), SsiError> {
    let ([pu0, pu1], [pv0, pv1]) = patch.domain();
    let u_lo = domain.u0.max(pu0);
    let u_hi = domain.u1.min(pu1);
    let v_lo = domain.v0.max(pv0);
    let v_hi = domain.v1.min(pv1);
    if u_hi <= u_lo || v_hi <= v_lo {
        return Err(SsiError::InvalidDomain);
    }

    // Measure average Jacobian area element and verify patch is non-degenerate and unfoldable.
    const GRID: usize = 10;
    let mut normals: Vec<Vec<Option<Vector3>>> = Vec::with_capacity(GRID + 1);
    let mut max_area_elem = 0.0_f64;
    for i in 0..=GRID {
        let u = u_lo + (u_hi - u_lo) * (i as f64 / GRID as f64);
        let mut row = Vec::with_capacity(GRID + 1);
        for j in 0..=GRID {
            let v = v_lo + (v_hi - v_lo) * (j as f64 / GRID as f64);
            let (_, du, dv) = crate::nurbs::evaluate(patch, u, v);
            let cross = du.cross(dv);
            let area = cross.length();
            if area.is_finite() {
                max_area_elem = max_area_elem.max(area);
            }
            row.push(crate::nurbs::normal(patch, u, v));
        }
        normals.push(row);
    }
    if !(max_area_elem.is_finite() && max_area_elem > 0.0) {
        return Err(SsiError::DegenerateSurface(
            "collapsed zero-area NURBS patch",
        ));
    }

    // Confirm genuine surface folds by bisecting any adjacent grid pair with opposing normals.
    // Smooth high-curvature patches reduce their angle monotonically under bisection, whereas a
    // fold crease retains a ~180° flip across a vanishing Jacobian.
    let uv_at = |i: usize, j: usize| {
        (
            u_lo + (u_hi - u_lo) * (i as f64 / GRID as f64),
            v_lo + (v_hi - v_lo) * (j as f64 / GRID as f64),
        )
    };
    for i in 0..=GRID {
        for j in 0..=GRID {
            let Some(n0) = normals[i][j] else {
                continue;
            };
            let (u0, v0) = uv_at(i, j);
            for (ni, nj) in [(i + 1, j), (i, j + 1)] {
                if ni > GRID || nj > GRID {
                    continue;
                }
                let Some(n1) = normals[ni][nj] else {
                    continue;
                };
                if n0.dot(n1) < 0.0 {
                    let (u1, v1) = uv_at(ni, nj);
                    if confirms_fold(patch, (u0, v0), n0, (u1, v1), n1, max_area_elem) {
                        return Err(SsiError::DegenerateSurface(
                            "self-intersecting or folded NURBS patch",
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn confirms_fold(
    patch: &NurbsSurface,
    mut p0: (f64, f64),
    mut n0: Vector3,
    mut p1: (f64, f64),
    mut n1: Vector3,
    max_area_elem: f64,
) -> bool {
    for _ in 0..16 {
        let mid = (0.5 * (p0.0 + p1.0), 0.5 * (p0.1 + p1.1));
        let (_, du, dv) = crate::nurbs::evaluate(patch, mid.0, mid.1);
        let area = du.cross(dv).length();
        if area <= max_area_elem * 1e-8 && n0.dot(n1) < -0.5 {
            return true;
        }
        let Some(nm) = crate::nurbs::normal(patch, mid.0, mid.1) else {
            return n0.dot(n1) < -0.5;
        };
        if n0.dot(nm) < n1.dot(nm) {
            p1 = mid;
            n1 = nm;
        } else {
            p0 = mid;
            n0 = nm;
        }
        if n0.dot(n1) > 0.25 {
            return false;
        }
    }
    n0.dot(n1) < -0.5
}

fn check_planar_nurbs_pair(
    surf_a: &SurfaceDef,
    patch_a: &NurbsSurface,
    domain_a: Domain,
    surf_b: &SurfaceDef,
    patch_b: &NurbsSurface,
    domain_b: Domain,
    tolerance: Tolerance,
) -> Option<SsiOutcome> {
    let lin = (tolerance.linear() * 10.0).max(1e-9);
    let ang = tolerance.angular().max(1e-6);
    let (oa, na) = crate::nurbs::support_plane(patch_a, lin)?;
    let (ob, nb) = crate::nurbs::support_plane(patch_b, lin)?;
    if na.cross(nb).length() > ang {
        return None;
    }
    let gap = (Vector3::from(ob) - Vector3::from(oa)).dot(na).abs();
    if gap > lin {
        return Some(SsiOutcome::Disjoint);
    }
    if patches_overlap(surf_a, domain_a, surf_b, domain_b, tolerance) {
        Some(SsiOutcome::Coincident {
            same_sense: na.dot(nb) > 0.0,
        })
    } else {
        Some(SsiOutcome::Disjoint)
    }
}

#[allow(clippy::too_many_arguments)]
fn has_singular_surface_overlap(
    surf_a: &SurfaceDef,
    patch_a: &NurbsSurface,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    patch_b: &NurbsSurface,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
    scale: f64,
) -> bool {
    let lin = (tolerance.linear() * 4.0).max(scale * 1e-9);
    let ang = (tolerance.angular() * 4.0).max(1e-5);
    let mut hits: Vec<Point3> = Vec::new();
    const SAMPLES: usize = 5;
    for i in 1..SAMPLES {
        let u = domain_a.u0 + (domain_a.u1 - domain_a.u0) * (i as f64 / SAMPLES as f64);
        for j in 1..SAMPLES {
            let v = domain_a.v0 + (domain_a.v1 - domain_a.v0) * (j as f64 / SAMPLES as f64);
            let sa = eval_nurbs_folded(surf_a, domain_a, period_a, u, v);
            let Some(na) = sa.normal.normalized() else {
                continue;
            };
            let Some(proj) = surf_b.closest_point(sa.point, Some(domain_b), tolerance.linear())
            else {
                continue;
            };
            if proj.distance > lin {
                continue;
            }
            let sb = eval_nurbs_folded(surf_b, domain_b, period_b, proj.u, proj.v);
            let Some(nb) = sb.normal.normalized() else {
                continue;
            };
            if na.cross(nb).length() > ang {
                continue;
            }
            if second_form_coincides(surf_a, (u, v), surf_b, (proj.u, proj.v), na) {
                hits.push(sa.point);
            }
        }
    }
    let _ = (patch_a, patch_b);
    has_non_collinear_tangent_overlap(&hits, tolerance, scale)
}

fn second_form_coincides(
    surf_a: &SurfaceDef,
    uv_a: (f64, f64),
    surf_b: &SurfaceDef,
    uv_b: (f64, f64),
    ref_normal: Vector3,
) -> bool {
    let da = evaluate_d2(surf_a, uv_a.0, uv_a.1);
    let db = evaluate_d2(surf_b, uv_b.0, uv_b.1);
    let (e1, e2) = CurveDef::basis(ref_normal);
    let form = |d: &super::tangency::SurfaceD2| {
        let l = d.duu.dot(ref_normal);
        let m = d.duv.dot(ref_normal);
        let n = d.dvv.dot(ref_normal);
        let (a1, b1) = surface_rates(d.du, d.dv, e1);
        let (a2, b2) = surface_rates(d.du, d.dv, e2);
        let h11 = l * a1 * a1 + 2.0 * m * a1 * b1 + n * b1 * b1;
        let h22 = l * a2 * a2 + 2.0 * m * a2 * b2 + n * b2 * b2;
        let h12 = l * a1 * a2 + m * (a1 * b2 + a2 * b1) + n * b1 * b2;
        [h11, h12, h22]
    };
    let fa = form(&da);
    let fb = form(&db);
    let mag = fa
        .iter()
        .chain(fb.iter())
        .map(|v| v.abs())
        .fold(0.0_f64, f64::max)
        .max(1.0);
    let diff = (fa[0] - fb[0])
        .abs()
        .max((fa[1] - fb[1]).abs())
        .max((fa[2] - fb[2]).abs());
    diff <= 1e-4 * mag
}

fn has_non_collinear_tangent_overlap(points: &[Point3], tolerance: Tolerance, scale: f64) -> bool {
    if points.len() < 3 {
        return false;
    }
    let min_area = (tolerance.linear() * 10.0).max(scale * 1e-5).powi(2);
    let p0 = points[0];
    for i in 1..points.len() {
        let v1 = points[i] - p0;
        if v1.length() <= tolerance.linear() * 10.0 {
            continue;
        }
        for p2 in points.iter().skip(i + 1) {
            let area = 0.5 * v1.cross(*p2 - p0).length();
            if area > min_area {
                return true;
            }
        }
    }
    false
}

// ---------------------------------------------------------------------------------------------
// Periodic NURBS evaluation & 4-variable damped Newton seed refinement
// ---------------------------------------------------------------------------------------------

fn nurbs_periods(patch: &NurbsSurface, tolerance: Tolerance) -> (Option<f64>, Option<f64>) {
    let surf = SurfaceDef::Nurbs(Box::new(patch.clone()));
    let (mut pu, mut pv) = surf.period();
    let ([u0, u1], [v0, v1]) = patch.domain();
    let admit = (tolerance.linear() * 10.0).max(1e-9);
    if pu.is_none() && u1 > u0 {
        let closes_u = (0..=4).all(|k| {
            let v = v0 + (v1 - v0) * (k as f64 / 4.0);
            crate::nurbs::evaluate(patch, u0, v)
                .0
                .distance(crate::nurbs::evaluate(patch, u1, v).0)
                <= admit
        });
        if closes_u {
            pu = Some(u1 - u0);
        }
    }
    if pv.is_none() && v1 > v0 {
        let closes_v = (0..=4).all(|k| {
            let u = u0 + (u1 - u0) * (k as f64 / 4.0);
            crate::nurbs::evaluate(patch, u, v0)
                .0
                .distance(crate::nurbs::evaluate(patch, u, v1).0)
                <= admit
        });
        if closes_v {
            pv = Some(v1 - v0);
        }
    }
    (pu, pv)
}

fn fold_axis(val: f64, lo: f64, hi: f64, period: Option<f64>) -> f64 {
    if val >= lo && val <= hi {
        return val;
    }
    if let Some(p) = period
        && p.is_finite()
        && p > 0.0
    {
        let span = hi - lo;
        if (span - p).abs() <= 1e-6 * p {
            let mut f = lo + (val - lo).rem_euclid(p);
            if f > hi {
                f = hi;
            }
            return f;
        }
    }
    val.clamp(lo, hi)
}

fn eval_nurbs_folded(
    surf: &SurfaceDef,
    domain: Domain,
    period: (Option<f64>, Option<f64>),
    u: f64,
    v: f64,
) -> SurfaceSample {
    let uf = fold_axis(u, domain.u0, domain.u1, period.0);
    let vf = fold_axis(v, domain.v0, domain.v1, period.1);
    surf.eval(uf, vf)
}

fn fold_nurbs_params(
    params: Params,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
) -> Params {
    Params([
        fold_axis(params.get(U_A), domain_a.u0, domain_a.u1, period_a.0),
        fold_axis(params.get(V_A), domain_a.v0, domain_a.v1, period_a.1),
        fold_axis(params.get(U_B), domain_b.u0, domain_b.u1, period_b.0),
        fold_axis(params.get(V_B), domain_b.v0, domain_b.v1, period_b.1),
    ])
}

fn nurbs_limits(
    index: usize,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
) -> Limits {
    match index {
        U_A => Limits {
            low: domain_a.u0,
            high: domain_a.u1,
            period: period_a.0,
        },
        V_A => Limits {
            low: domain_a.v0,
            high: domain_a.v1,
            period: period_a.1,
        },
        U_B => Limits {
            low: domain_b.u0,
            high: domain_b.u1,
            period: period_b.0,
        },
        _ => Limits {
            low: domain_b.v0,
            high: domain_b.v1,
            period: period_b.1,
        },
    }
}

fn nurbs_agreement(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    params: Params,
) -> (Vector3, [Vector3; 4], SurfaceSample, SurfaceSample) {
    let fa = eval_nurbs_folded(surf_a, domain_a, period_a, params.get(U_A), params.get(V_A));
    let fb = eval_nurbs_folded(surf_b, domain_b, period_b, params.get(U_B), params.get(V_B));
    let cols = [fa.du, fa.dv, fb.du * -1.0, fb.dv * -1.0];
    (fa.point - fb.point, cols, fa, fb)
}

/// Length of the shortest vector whose projections on two unit normals are `a` and
/// `b`. Near tangency a small gap between faces may hide a large displacement
/// of their intersection. Parallel normals only constrain one direction.
fn section_magnitude(na: Vector3, a: f64, nb: Vector3, b: f64) -> f64 {
    let sine = na.cross(nb).length();
    if sine > 1e-12 {
        (nb * a - na * b).length() / sine
    } else {
        a.abs().max(b.abs())
    }
}

fn section_offset(point: Point3, a: &SurfaceSample, b: &SurfaceSample) -> f64 {
    let da = point - a.point;
    let db = point - b.point;
    section_magnitude(a.normal, da.dot(a.normal), b.normal, db.dot(b.normal))
}

#[allow(clippy::too_many_arguments)]
fn refine_nurbs_seed(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    start: Params,
    tolerance: Tolerance,
) -> Option<Params> {
    let target = precision(tolerance);
    let mut params = fold_nurbs_params(start, domain_a, period_a, domain_b, period_b);
    let mut damping = 1e-6;
    let mut best = params;
    let mut best_residual = f64::INFINITY;
    let mut pinned = [false; 4];

    for _ in 0..32 {
        let (residual, mut cols, a, b) = nurbs_agreement(
            surf_a, domain_a, period_a, surf_b, domain_b, period_b, params,
        );
        let len = residual.length();
        if !len.is_finite() {
            return None;
        }
        if len < best_residual {
            best_residual = len;
            best = params;
        }
        if len.max(section_offset(a.point, &a, &b)) <= target {
            return Some(params);
        }
        for (col, blocked) in cols.iter_mut().zip(pinned) {
            if blocked {
                *col = Vector3::ZERO;
            }
        }
        let mut mat = vec![vec![0.0; 4]; 4];
        let mut grad = [0.0; 4];
        for (r, row) in mat.iter_mut().enumerate() {
            for (c, entry) in row.iter_mut().enumerate() {
                *entry = cols[r].dot(cols[c]);
            }
            grad[r] = cols[r].dot(residual);
        }
        let diag_max = (0..4)
            .map(|i| mat[i][i].abs())
            .fold(0.0_f64, f64::max)
            .max(f64::MIN_POSITIVE);
        for (i, row) in mat.iter_mut().enumerate() {
            row[i] += damping * diag_max;
        }
        let step = solve(mat, vec![-grad[0], -grad[1], -grad[2], -grad[3]])?;
        if step.iter().any(|v| !v.is_finite()) {
            return None;
        }
        let mut trial = params;
        for (i, delta) in step.iter().enumerate() {
            let lim = nurbs_limits(i, domain_a, period_a, domain_b, period_b);
            let span = (lim.high - lim.low).abs().max(1e-12);
            let clamped_delta = delta.clamp(-0.5 * span, 0.5 * span);
            trial.set(i, params.get(i) + clamped_delta);
        }
        let next = fold_nurbs_params(trial, domain_a, period_a, domain_b, period_b);
        pinned = std::array::from_fn(|i| {
            let lim = nurbs_limits(i, domain_a, period_a, domain_b, period_b);
            !wraps(lim) && next.get(i) == params.get(i) && trial.get(i) != next.get(i)
        });
        let next_len =
            nurbs_agreement(surf_a, domain_a, period_a, surf_b, domain_b, period_b, next)
                .0
                .length();
        if next_len < len {
            params = next;
            damping = (damping * 0.3).max(1e-12);
        } else {
            damping = (damping * 10.0).min(1e12);
        }
    }
    // A seed may still represent a singular contact. Keep it for tangency
    // classification even if the two normals cannot locate a regular branch.
    (best_residual <= target * 4.0).then_some(best)
}

fn near_nurbs_params(
    left: Params,
    right: Params,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
) -> bool {
    (0..4).all(|i| {
        let lim = nurbs_limits(i, domain_a, period_a, domain_b, period_b);
        let extent = (lim.high - lim.low).abs().max(f64::MIN_POSITIVE);
        wrap_delta(left.get(i) - right.get(i), lim.period).abs() <= 1e-8 * extent
    })
}

fn unwrap_nurbs(
    value: Params,
    previous: Params,
    period_a: (Option<f64>, Option<f64>),
    period_b: (Option<f64>, Option<f64>),
) -> Params {
    let periods = [period_a.0, period_a.1, period_b.0, period_b.1];
    let mut out = value;
    for i in [U_A, V_A, U_B, V_B] {
        let prev = previous.get(i);
        out.set(i, prev + wrap_delta(value.get(i) - prev, periods[i]));
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn nurbs_tangent(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    params: Params,
    tolerance: Tolerance,
) -> Option<Vector3> {
    let fa = eval_nurbs_folded(surf_a, domain_a, period_a, params.get(U_A), params.get(V_A));
    let fb = eval_nurbs_folded(surf_b, domain_b, period_b, params.get(U_B), params.get(V_B));
    let cross = fa.normal.cross(fb.normal);
    let len = cross.length();
    if !len.is_finite() || len <= tolerance.angular().max(1e-12) {
        return None;
    }
    cross.normalized()
}

// ---------------------------------------------------------------------------------------------
// Curvature-adaptive bidirectional marching + damped 3×3 boundary-constrained Newton landing
// ---------------------------------------------------------------------------------------------

fn nurbs_sample_at(
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    params: Params,
) -> Sample {
    let fa = eval_nurbs_folded(surf_a, domain_a, period_a, params.get(U_A), params.get(V_A));
    Sample {
        point: fa.point,
        ua: params.get(U_A),
        va: params.get(V_A),
        ub: params.get(U_B),
        vb: params.get(V_B),
    }
}

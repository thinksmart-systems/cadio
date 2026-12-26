//! Pure-Rust variational NURBS surface fairing minimizing thin-plate energy
//! `E_tp(S) = ∬ (||S_uu||^2 + 2 ||S_uv||^2 + ||S_vv||^2) du dv` under `C0`/`G1`/`G2` boundary
//! constraints and strict `delta_max`.

use cadio_model::{FairingBoundaryConstraint, NurbsSurface, Point3, Tolerance};

use crate::curvature_comb::{CurvatureCombOptions, CurvatureMetric, sample_face_comb};
use crate::error::KernelError;
use crate::shell::sheet_body_from_surfaces;

use super::deviation::{certified_surface_deviation_within, tighten_surface_deviation_bound};
use super::{
    GAUSS6_NODES, GAUSS6_WEIGHTS, cholesky_solve_multi, ders_basis_funs, evaluate_surface_d3,
    find_span, is_clamped_knots, knot_spans, pcg_solve,
};

/// Configuration for variational NURBS surface fairing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FairSurfaceOptions {
    /// Boundary continuity lock applied to all four sides (`Free`, `C0`, `G1`, or `G2`).
    pub boundary: FairingBoundaryConstraint,
    /// Strict maximum point-wise Euclidean deviation bound (`> 0.0`, finite).
    pub delta_max: f64,
    /// Optional non-negative fidelity damping weight (`>= 0.0`). Defaults to `0.0`.
    pub smoothing_weight: f64,
    /// Maximum trust-region reweighting iterations (`>= 1`). Defaults to `8`.
    pub max_iterations: usize,
}

impl FairSurfaceOptions {
    /// Standard options with `boundary` lock and strict deviation bound `delta_max`.
    pub fn new(boundary: FairingBoundaryConstraint, delta_max: f64) -> Self {
        Self {
            boundary,
            delta_max,
            smoothing_weight: 0.0,
            max_iterations: 8,
        }
    }
}

/// Quantitative report returned by [`fair_surface`].
#[derive(Clone, Debug, PartialEq)]
pub struct FairSurfaceReport {
    /// Faired NURBS surface preserving degrees, knots, and strictly positive weights.
    pub surface: NurbsSurface,
    /// Thin-plate energy before fairing.
    pub initial_energy: f64,
    /// Thin-plate energy after fairing (`<= initial_energy`).
    pub final_energy: f64,
    /// Maximum evaluated point-wise Euclidean deviation from the original surface (`<= delta_max`).
    pub max_deviation: f64,
    /// Mean-curvature comb total variation across isoparametric strands before fairing.
    pub initial_curvature_tv: f64,
    /// Mean-curvature comb total variation across isoparametric strands after fairing.
    pub final_curvature_tv: f64,
    /// Number of trust-region / line-search refinement iterations performed.
    pub iterations: usize,
}

/// Compute exact thin-plate energy `∬ (||S_uu||^2 + 2 ||S_uv||^2 + ||S_vv||^2) du dv` over all
/// tensor-product knot cells using 6x6 Gauss-Legendre quadrature and exact rational derivatives.
pub fn surface_thin_plate_energy(surface: &NurbsSurface) -> Result<f64, KernelError> {
    surface.validate().map_err(|_| KernelError::Degenerate {
        what: "surface is not a well-formed rational B-spline surface",
    })?;
    let u_spans = knot_spans(&surface.knots_u, surface.degree_u, surface.control.len());
    let v_spans = knot_spans(&surface.knots_v, surface.degree_v, surface.control[0].len());
    let mut energy = 0.0;
    for &(ua, ub) in &u_spans {
        let half_u = 0.5 * (ub - ua);
        let mid_u = 0.5 * (ua + ub);
        for &(va, vb) in &v_spans {
            let half_v = 0.5 * (vb - va);
            let mid_v = 0.5 * (va + vb);
            for (&nu_node, &wu_q) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
                let u = mid_u + half_u * nu_node;
                for (&nv_node, &wv_q) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
                    let v = mid_v + half_v * nv_node;
                    let d = evaluate_surface_d3(surface, u, v);
                    let integrand = d.duu.dot(d.duu) + 2.0 * d.duv.dot(d.duv) + d.dvv.dot(d.dvv);
                    energy += (wu_q * half_u) * (wv_q * half_v) * integrand;
                }
            }
        }
    }
    Ok(energy)
}

/// Fair a [`NurbsSurface`] by minimizing thin-plate energy under `options.boundary` and
/// `options.delta_max`.
pub fn fair_surface(
    surface: &NurbsSurface,
    options: &FairSurfaceOptions,
) -> Result<FairSurfaceReport, KernelError> {
    surface.validate().map_err(|_| KernelError::Degenerate {
        what: "surface is not a well-formed rational B-spline surface",
    })?;
    if !options.delta_max.is_finite() || options.delta_max <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "fair_surface delta_max must be finite and strictly positive",
        });
    }
    if !options.smoothing_weight.is_finite() || options.smoothing_weight < 0.0 {
        return Err(KernelError::Degenerate {
            what: "fair_surface smoothing_weight must be finite and non-negative",
        });
    }
    if surface.degree_u < 2 && surface.degree_v < 2 {
        return Err(KernelError::Degenerate {
            what: "fair_surface requires a surface of degree at least 2 in u or v",
        });
    }
    if !is_clamped_knots(&surface.knots_u, surface.degree_u, surface.control.len())
        || !is_clamped_knots(&surface.knots_v, surface.degree_v, surface.control[0].len())
    {
        return Err(KernelError::Degenerate {
            what: "fair_surface requires clamped u and v knot vectors",
        });
    }

    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let locked = options.boundary.locked_rings();
    let min_cp = options.boundary.min_control_points();
    if nu < min_cp || nv < min_cp || 2 * locked >= nu || 2 * locked >= nv {
        return Err(KernelError::Degenerate {
            what: "fair_surface lacks sufficient interior control points for the requested boundary constraint",
        });
    }

    let initial_energy = surface_thin_plate_energy(surface)?;
    let initial_curvature_tv = surface_comb_total_variation(surface);

    let mut free_coords: Vec<(usize, usize)> = Vec::new();
    for i in locked..(nu - locked) {
        for j in locked..(nv - locked) {
            free_coords.push((i, j));
        }
    }
    let m = free_coords.len();

    let h_full = if surface.is_polynomial() {
        assemble_poly_thin_plate_gram(surface)
    } else {
        assemble_rational_thin_plate_gram(surface)
    };

    let idx_of = |i: usize, j: usize| i * nv + j;
    let total_cp = nu * nv;

    let mut h_ff = vec![vec![0.0; m]; m];
    let mut g_rhs = [vec![0.0; m], vec![0.0; m], vec![0.0; m]];
    let mut trace = 0.0;

    for (fi, &(ri, ci)) in free_coords.iter().enumerate() {
        let gi = idx_of(ri, ci);
        trace += h_full[gi][gi];
        for (fj, &(rj, cj)) in free_coords.iter().enumerate() {
            h_ff[fi][fj] = h_full[gi][idx_of(rj, cj)];
        }
        let mut gx = 0.0;
        let mut gy = 0.0;
        let mut gz = 0.0;
        for gj in 0..total_cp {
            let hij = h_full[gi][gj];
            if hij == 0.0 {
                continue;
            }
            let pj = surface.control[gj / nv][gj % nv];
            gx += hij * pj.x;
            gy += hij * pj.y;
            gz += hij * pj.z;
        }
        g_rhs[0][fi] = -gx;
        g_rhs[1][fi] = -gy;
        g_rhs[2][fi] = -gz;
    }

    let safe_limit = options.delta_max * (1.0 - 1e-12);
    let base_lambda = options.smoothing_weight + (trace / m as f64).max(1.0) * 1e-10;
    let mut point_penalties = vec![base_lambda; m];
    let max_iters = options.max_iterations.max(1);
    let mut best_surface = surface.clone();
    let mut best_energy = initial_energy;
    let mut best_dev = 0.0;
    let mut iterations = 0usize;

    for iter in 0..max_iters {
        iterations = iter + 1;
        let deltas = if m <= 192 {
            let mut a = h_ff.clone();
            for fi in 0..m {
                a[fi][fi] += point_penalties[fi];
            }
            match cholesky_solve_multi(&a, &g_rhs) {
                Some(sol) => sol,
                None => {
                    for slot in &mut point_penalties {
                        *slot = (*slot * 10.0).max(1e-6);
                    }
                    continue;
                }
            }
        } else {
            let diag: Vec<f64> = (0..m).map(|i| h_ff[i][i] + point_penalties[i]).collect();
            let matvec = |x: &[f64]| -> Vec<f64> {
                let mut y = vec![0.0; m];
                for i in 0..m {
                    let mut acc = point_penalties[i] * x[i];
                    for (j, &xj) in x.iter().enumerate() {
                        acc += h_ff[i][j] * xj;
                    }
                    y[i] = acc;
                }
                y
            };
            vec![
                pcg_solve(m, matvec, &diag, &g_rhs[0], 1e-12, 4 * m.max(32)),
                pcg_solve(m, matvec, &diag, &g_rhs[1], 1e-12, 4 * m.max(32)),
                pcg_solve(m, matvec, &diag, &g_rhs[2], 1e-12, 4 * m.max(32)),
            ]
        };

        let mut candidate_ctrl = surface.control.clone();
        let mut max_cp_shift = 0.0_f64;
        for (fi, &(ri, ci)) in free_coords.iter().enumerate() {
            let dx = deltas[0][fi];
            let dy = deltas[1][fi];
            let dz = deltas[2][fi];
            let shift = (dx * dx + dy * dy + dz * dz).sqrt();
            max_cp_shift = max_cp_shift.max(shift);
            candidate_ctrl[ri][ci] = Point3::new(
                surface.control[ri][ci].x + dx,
                surface.control[ri][ci].y + dy,
                surface.control[ri][ci].z + dz,
            );
        }
        if max_cp_shift <= 1e-14 {
            break;
        }

        let (feasible_ctrl, dev, energy) = line_search_surface(
            surface,
            &best_surface.control,
            &candidate_ctrl,
            safe_limit,
            best_dev,
        )?;
        if energy < best_energy {
            best_energy = energy;
            best_dev = dev;
            best_surface = NurbsSurface::new(
                surface.degree_u,
                surface.degree_v,
                feasible_ctrl,
                surface.weights.clone(),
                surface.knots_u.clone(),
                surface.knots_v.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "faired surface failed spline validation",
            })?;
        }

        // Also test radially-clamped per-control-point projection (`||P - P_0|| <= delta_max`).
        let mut clamped_ctrl = candidate_ctrl.clone();
        let mut any_clamped = false;
        for &(ri, ci) in &free_coords {
            let p0 = surface.control[ri][ci];
            let p1 = clamped_ctrl[ri][ci];
            let dist = p0.distance(p1);
            if dist > safe_limit {
                let s = safe_limit / dist;
                clamped_ctrl[ri][ci] = Point3::new(
                    p0.x + (p1.x - p0.x) * s,
                    p0.y + (p1.y - p0.y) * s,
                    p0.z + (p1.z - p0.z) * s,
                );
                any_clamped = true;
            }
        }
        if any_clamped {
            let (proj_ctrl, proj_dev, proj_energy) = line_search_surface(
                surface,
                &best_surface.control,
                &clamped_ctrl,
                safe_limit,
                best_dev,
            )?;
            if proj_energy < best_energy {
                best_energy = proj_energy;
                best_dev = proj_dev;
                best_surface = NurbsSurface::new(
                    surface.degree_u,
                    surface.degree_v,
                    proj_ctrl,
                    surface.weights.clone(),
                    surface.knots_u.clone(),
                    surface.knots_v.clone(),
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "projected faired surface failed spline validation",
                })?;
            }
        }

        let (full_ok, _) = certified_surface_deviation_within(surface, &candidate_ctrl, safe_limit);
        if full_ok {
            break;
        }

        let mut reweighted = false;
        for (fi, &(ri, ci)) in free_coords.iter().enumerate() {
            let shift = surface.control[ri][ci].distance(candidate_ctrl[ri][ci]);
            if shift > options.delta_max {
                let ratio = (shift / options.delta_max).clamp(1.25, 16.0);
                point_penalties[fi] =
                    (point_penalties[fi] + (trace / m as f64).max(1.0) * 1e-4) * ratio * ratio;
                reweighted = true;
            }
        }
        if !reweighted {
            for slot in &mut point_penalties {
                *slot = (*slot + (trace / m as f64).max(1.0) * 1e-4) * 4.0;
            }
        }
    }

    let reported_dev = tighten_surface_deviation_bound(surface, &best_surface.control, best_dev);
    let final_curvature_tv = surface_comb_total_variation(&best_surface);
    Ok(FairSurfaceReport {
        surface: best_surface,
        initial_energy,
        final_energy: best_energy,
        max_deviation: reported_dev,
        initial_curvature_tv,
        final_curvature_tv,
        iterations,
    })
}

type Gram1dTriplet = (Vec<Vec<f64>>, Vec<Vec<f64>>, Vec<Vec<f64>>);

/// Assemble exact 1D B-spline Gram matrices `(G0, G1, G2)` where `G_k[i][j] = ∫ N_i^(k) N_j^(k) dt`.
fn assemble_1d_gram_matrices(knots: &[f64], degree: usize, n_ctrl: usize) -> Gram1dTriplet {
    let mut g0 = vec![vec![0.0; n_ctrl]; n_ctrl];
    let mut g1 = vec![vec![0.0; n_ctrl]; n_ctrl];
    let mut g2 = vec![vec![0.0; n_ctrl]; n_ctrl];
    for (a, b) in knot_spans(knots, degree, n_ctrl) {
        let half = 0.5 * (b - a);
        let mid = 0.5 * (a + b);
        for (&node, &weight) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
            let t = mid + half * node;
            let span = find_span(knots, degree, n_ctrl, t);
            let ders = ders_basis_funs(knots, degree, span, t, 2);
            let w = weight * half;
            for i in 0..=degree {
                let gi = span - degree + i;
                for j in 0..=degree {
                    let gj = span - degree + j;
                    g0[gi][gj] += w * ders[0][i] * ders[0][j];
                    g1[gi][gj] += w * ders[1][i] * ders[1][j];
                    g2[gi][gj] += w * ders[2][i] * ders[2][j];
                }
            }
        }
    }
    (g0, g1, g2)
}

/// Exact Kronecker-product thin-plate Gram matrix for polynomial surfaces.
fn assemble_poly_thin_plate_gram(surface: &NurbsSurface) -> Vec<Vec<f64>> {
    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let (gu0, gu1, gu2) = assemble_1d_gram_matrices(&surface.knots_u, surface.degree_u, nu);
    let (gv0, gv1, gv2) = assemble_1d_gram_matrices(&surface.knots_v, surface.degree_v, nv);
    let total = nu * nv;
    let mut h = vec![vec![0.0; total]; total];
    for iu in 0..nu {
        for ju in 0..nu {
            let a2 = gu2[iu][ju];
            let a1 = gu1[iu][ju];
            let a0 = gu0[iu][ju];
            if a2 == 0.0 && a1 == 0.0 && a0 == 0.0 {
                continue;
            }
            for iv in 0..nv {
                let row = iu * nv + iv;
                for jv in 0..nv {
                    let col = ju * nv + jv;
                    h[row][col] = a2 * gv0[iv][jv] + 2.0 * a1 * gv1[iv][jv] + a0 * gv2[iv][jv];
                }
            }
        }
    }
    h
}

/// Exact cell-by-cell rational thin-plate Gram matrix holding strictly positive weights fixed.
fn assemble_rational_thin_plate_gram(surface: &NurbsSurface) -> Vec<Vec<f64>> {
    let nu = surface.control.len();
    let nv = surface.control[0].len();
    let pu = surface.degree_u;
    let pv = surface.degree_v;
    let total = nu * nv;
    let mut h = vec![vec![0.0; total]; total];
    let u_spans = knot_spans(&surface.knots_u, pu, nu);
    let v_spans = knot_spans(&surface.knots_v, pv, nv);
    let active_count = (pu + 1) * (pv + 1);

    for &(ua, ub) in &u_spans {
        let half_u = 0.5 * (ub - ua);
        let mid_u = 0.5 * (ua + ub);
        for &(va, vb) in &v_spans {
            let half_v = 0.5 * (vb - va);
            let mid_v = 0.5 * (va + vb);
            for (&nu_node, &wu_q) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
                let u = mid_u + half_u * nu_node;
                let span_u = find_span(&surface.knots_u, pu, nu, u);
                let du_b = ders_basis_funs(&surface.knots_u, pu, span_u, u, 2);
                for (&nv_node, &wv_q) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
                    let v = mid_v + half_v * nv_node;
                    let span_v = find_span(&surface.knots_v, pv, nv, v);
                    let dv_b = ders_basis_funs(&surface.knots_v, pv, span_v, v, 2);

                    let mut w00 = 0.0;
                    let mut w10 = 0.0;
                    let mut w01 = 0.0;
                    let mut w20 = 0.0;
                    let mut w11 = 0.0;
                    let mut w02 = 0.0;
                    for iu in 0..=pu {
                        let r = span_u - pu + iu;
                        for iv in 0..=pv {
                            let c = span_v - pv + iv;
                            let w = surface.weights[r][c];
                            w00 += w * du_b[0][iu] * dv_b[0][iv];
                            w10 += w * du_b[1][iu] * dv_b[0][iv];
                            w01 += w * du_b[0][iu] * dv_b[1][iv];
                            w20 += w * du_b[2][iu] * dv_b[0][iv];
                            w11 += w * du_b[1][iu] * dv_b[1][iv];
                            w02 += w * du_b[0][iu] * dv_b[2][iv];
                        }
                    }
                    let inv_w = if w00.abs() > f64::MIN_POSITIVE {
                        1.0 / w00
                    } else {
                        1.0
                    };
                    let mut indices = Vec::with_capacity(active_count);
                    let mut ruu = Vec::with_capacity(active_count);
                    let mut ruv = Vec::with_capacity(active_count);
                    let mut rvv = Vec::with_capacity(active_count);
                    for iu in 0..=pu {
                        let r = span_u - pu + iu;
                        for iv in 0..=pv {
                            let c = span_v - pv + iv;
                            let w = surface.weights[r][c];
                            let a00 = w * du_b[0][iu] * dv_b[0][iv];
                            let a10 = w * du_b[1][iu] * dv_b[0][iv];
                            let a01 = w * du_b[0][iu] * dv_b[1][iv];
                            let a20 = w * du_b[2][iu] * dv_b[0][iv];
                            let a11 = w * du_b[1][iu] * dv_b[1][iv];
                            let a02 = w * du_b[0][iu] * dv_b[2][iv];

                            let r00 = a00 * inv_w;
                            let r10 = (a10 - r00 * w10) * inv_w;
                            let r01 = (a01 - r00 * w01) * inv_w;
                            let r20 = (a20 - 2.0 * r10 * w10 - r00 * w20) * inv_w;
                            let r11 = (a11 - r10 * w01 - r01 * w10 - r00 * w11) * inv_w;
                            let r02 = (a02 - 2.0 * r01 * w01 - r00 * w02) * inv_w;
                            indices.push(r * nv + c);
                            ruu.push(r20);
                            ruv.push(r11);
                            rvv.push(r02);
                        }
                    }

                    let w_quad = (wu_q * half_u) * (wv_q * half_v);
                    for a_i in 0..active_count {
                        let gi = indices[a_i];
                        for a_j in 0..active_count {
                            let gj = indices[a_j];
                            h[gi][gj] += w_quad
                                * (ruu[a_i] * ruu[a_j]
                                    + 2.0 * ruv[a_i] * ruv[a_j]
                                    + rvv[a_i] * rvv[a_j]);
                        }
                    }
                }
            }
        }
    }
    h
}

fn line_search_surface(
    orig: &NurbsSurface,
    base_ctrl: &[Vec<Point3>],
    target_ctrl: &[Vec<Point3>],
    safe_limit: f64,
    base_dev: f64,
) -> Result<(Vec<Vec<Point3>>, f64, f64), KernelError> {
    let blend = |alpha: f64| -> Vec<Vec<Point3>> {
        base_ctrl
            .iter()
            .zip(target_ctrl)
            .map(|(r0, r1)| {
                r0.iter()
                    .zip(r1)
                    .map(|(p0, p1)| {
                        Point3::new(
                            p0.x + alpha * (p1.x - p0.x),
                            p0.y + alpha * (p1.y - p0.y),
                            p0.z + alpha * (p1.z - p0.z),
                        )
                    })
                    .collect()
            })
            .collect()
    };

    let eval_energy = |ctrl: &[Vec<Point3>]| -> Result<f64, KernelError> {
        let s = NurbsSurface::new(
            orig.degree_u,
            orig.degree_v,
            ctrl.to_vec(),
            orig.weights.clone(),
            orig.knots_u.clone(),
            orig.knots_v.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "line-search surface failed validation",
        })?;
        surface_thin_plate_energy(&s)
    };

    let (ok1, ub1) = certified_surface_deviation_within(orig, target_ctrl, safe_limit);
    if ok1 {
        let energy = eval_energy(target_ctrl)?;
        return Ok((target_ctrl.to_vec(), ub1, energy));
    }

    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best_ctrl = base_ctrl.to_vec();
    let mut best_ub = base_dev;

    for _ in 0..32 {
        let mid = 0.5 * (lo + hi);
        let ctrl = blend(mid);
        let (ok, ub) = certified_surface_deviation_within(orig, &ctrl, safe_limit);
        if ok {
            lo = mid;
            best_ctrl = ctrl;
            best_ub = ub;
        } else {
            hi = mid;
        }
    }
    let energy = eval_energy(&best_ctrl)?;
    Ok((best_ctrl, best_ub, energy))
}

/// Fair a single NURBS face inside an existing B-Rep `body` in place, preserving shared boundary
/// topology and validating the updated body.
///
/// `face_selector` is resolved first as an `EntityId` value and then as a 0-based face index.
pub fn fair_body_face(
    body: &cadio_model::Body,
    face_selector: u64,
    options: &FairSurfaceOptions,
) -> Result<(cadio_model::Body, FairSurfaceReport), KernelError> {
    let all_faces: Vec<&cadio_model::Face> =
        body.shells.iter().flat_map(|s| s.faces.iter()).collect();
    let target_face = all_faces
        .iter()
        .copied()
        .find(|f| f.id.value() == face_selector)
        .or_else(|| all_faces.get(face_selector as usize).copied())
        .ok_or(KernelError::Degenerate {
            what: "fair_surface target face not found on body",
        })?;
    let Some(cadio_model::SurfaceDef::Nurbs(ns)) = body.surface(target_face.surface) else {
        return Err(KernelError::Degenerate {
            what: "fair_surface requires a NURBS face",
        });
    };
    if all_faces.len() > 1 && options.boundary == FairingBoundaryConstraint::Free {
        return Err(KernelError::Degenerate {
            what: "fairing a face inside a multi-face body requires at least C0 boundary lock to keep edges watertight",
        });
    }
    if all_faces.len() == 1
        && options.boundary == FairingBoundaryConstraint::Free
        && !is_untrimmed_full_domain_nurbs_face(target_face, ns)
    {
        return Err(KernelError::Degenerate {
            what: "free surface fairing cannot rebuild a trimmed or holed face without losing trim loops; use at least C0 boundary lock",
        });
    }

    let report = fair_surface(ns, options)?;
    let mut updated = body.clone();
    if all_faces.len() == 1 && options.boundary == FairingBoundaryConstraint::Free {
        let mut sheet =
            sheet_body_from_surfaces(std::slice::from_ref(&report.surface), body.tolerance)
                .map_err(|_| KernelError::InvalidTopology {
                    check: "failed to rebuild single-face sheet body after free fairing",
                })?;
        if let Some(face) = sheet.shells.first_mut().and_then(|s| s.faces.first_mut()) {
            face.sense = target_face.sense;
        }
        crate::validate::validate(&sheet)
            .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
        return Ok((sheet, report));
    }

    updated.surfaces[target_face.surface.0] =
        cadio_model::SurfaceDef::Nurbs(Box::new(report.surface.clone()));
    crate::validate::validate(&updated)
        .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
    Ok((updated, report))
}

/// True iff `face` has a single non-internal 4-edge outer loop whose pcurves cover all four
/// full-length boundary sides of `ns.domain()` (zero holes, zero sub-domain or curved trims).
fn is_untrimmed_full_domain_nurbs_face(face: &cadio_model::Face, ns: &NurbsSurface) -> bool {
    if face.loops.len() != 1 || face.loops[0].internal {
        return false;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.len() != 4 {
        return false;
    }
    let ([u0, u1], [v0, v1]) = ns.domain();
    let tol = 1e-6 * ((u1 - u0).abs() + (v1 - v0).abs()).max(1.0);
    if let Some(dom) = face.domain
        && ((dom.u0 - u0).abs() > tol
            || (dom.u1 - u1).abs() > tol
            || (dom.v0 - v0).abs() > tol
            || (dom.v1 - v1).abs() > tol)
    {
        return false;
    }

    let mut seen_sides = [false; 4];
    for coedge in coedges {
        let Some(pc) = &coedge.pcurve else {
            return false;
        };
        let pts = [
            pc.point_at(0.0),
            pc.point_at(0.25),
            pc.point_at(0.5),
            pc.point_at(0.75),
            pc.point_at(1.0),
        ];
        let a = pts[0];
        let b = pts[4];
        let spans_v = ((a.y - v0).abs() <= tol && (b.y - v1).abs() <= tol)
            || ((a.y - v1).abs() <= tol && (b.y - v0).abs() <= tol);
        let spans_u = ((a.x - u0).abs() <= tol && (b.x - u1).abs() <= tol)
            || ((a.x - u1).abs() <= tol && (b.x - u0).abs() <= tol);

        let side_idx = if spans_v && pts.iter().all(|p| (p.x - u0).abs() <= tol) {
            Some(0)
        } else if spans_v && pts.iter().all(|p| (p.x - u1).abs() <= tol) {
            Some(1)
        } else if spans_u && pts.iter().all(|p| (p.y - v0).abs() <= tol) {
            Some(2)
        } else if spans_u && pts.iter().all(|p| (p.y - v1).abs() <= tol) {
            Some(3)
        } else {
            None
        };
        match side_idx {
            Some(idx) if !seen_sides[idx] => seen_sides[idx] = true,
            _ => return false,
        }
    }
    seen_sides.into_iter().all(|s| s)
}

/// Evaluate mean-curvature comb total variation across isoparametric strands of `surface` via
/// `cadio_kernel::curvature_comb::sample_face_comb`.
pub(crate) fn surface_comb_total_variation(surface: &NurbsSurface) -> f64 {
    let Ok(body) = sheet_body_from_surfaces(std::slice::from_ref(surface), Tolerance::default())
    else {
        return 0.0;
    };
    let Some(face_id) = body
        .shells
        .first()
        .and_then(|s| s.faces.first())
        .map(|f| f.id)
    else {
        return 0.0;
    };
    let opts = CurvatureCombOptions {
        metric: CurvatureMetric::Mean,
        samples: 24,
        iso_curves: 5,
        scale: 10.0,
        include_faces: true,
        include_edges: false,
    };
    let Ok(comb) = sample_face_comb(&body, face_id, &opts) else {
        return 0.0;
    };
    let mut tv = 0.0;
    for strand in &comb.strands {
        for pair in strand.samples.windows(2) {
            tv += (pair[1].curvature - pair[0].curvature).abs();
        }
    }
    tv
}

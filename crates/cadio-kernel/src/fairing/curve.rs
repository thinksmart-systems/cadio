//! Pure-Rust variational NURBS curve fairing minimizing bending energy
//! `E_bend(C) = ∫ ||C''(t)||^2 dt` under `C0`/`G1`/`G2` boundary constraints and strict `delta_max`.

use cadio_model::{
    Body, BodyKind, Builder, CurveDef, CurveRef, Edge, FairingBoundaryConstraint, NurbsCurve,
    Point3, Tolerance, Vertex,
};

use crate::curvature_comb::{CurvatureCombOptions, sample_edge_comb};
use crate::error::KernelError;

use super::{
    GAUSS6_NODES, GAUSS6_WEIGHTS, cholesky_solve_multi, evaluate_curve_d3, find_span, knot_spans,
    rational_curve_basis_d2,
};

/// Configuration for variational NURBS curve fairing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FairCurveOptions {
    /// Boundary continuity lock applied to both ends of the curve (`Free`, `C0`, `G1`, or `G2`).
    pub boundary: FairingBoundaryConstraint,
    /// Strict maximum point-wise Euclidean deviation bound (`> 0.0`, finite).
    pub delta_max: f64,
    /// Optional non-negative fidelity damping weight (`>= 0.0`). Defaults to `0.0`.
    pub smoothing_weight: f64,
    /// Maximum trust-region reweighting iterations (`>= 1`). Defaults to `8`.
    pub max_iterations: usize,
}

impl FairCurveOptions {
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

/// Quantitative report returned by [`fair_curve`].
#[derive(Clone, Debug, PartialEq)]
pub struct FairCurveReport {
    /// Faired NURBS curve preserving degree, knots, and strictly positive weights.
    pub curve: NurbsCurve,
    /// Bending energy `∫ ||C''(t)||^2 dt` before fairing.
    pub initial_energy: f64,
    /// Bending energy `∫ ||C''(t)||^2 dt` after fairing (`<= initial_energy`).
    pub final_energy: f64,
    /// Maximum evaluated point-wise Euclidean deviation from the original curve (`<= delta_max`).
    pub max_deviation: f64,
    /// Curvature comb total variation `Σ |κ_{k+1} - κ_k|` before fairing.
    pub initial_curvature_tv: f64,
    /// Curvature comb total variation `Σ |κ_{k+1} - κ_k|` after fairing.
    pub final_curvature_tv: f64,
    /// Number of trust-region / line-search refinement iterations performed.
    pub iterations: usize,
}

/// Compute exact bending energy `E_bend(C) = ∫ ||C''(t)||^2 dt` over all knot spans using
/// 6-point Gauss-Legendre quadrature and exact rational second derivatives.
pub fn curve_bending_energy(curve: &NurbsCurve) -> Result<f64, KernelError> {
    curve.validate().map_err(|_| KernelError::Degenerate {
        what: "curve is not a well-formed rational B-spline curve",
    })?;
    let mut energy = 0.0;
    for (a, b) in knot_spans(&curve.knots, curve.degree, curve.control.len()) {
        let half = 0.5 * (b - a);
        let mid = 0.5 * (a + b);
        for (&node, &weight) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
            let t = mid + half * node;
            let d = evaluate_curve_d3(curve, t);
            energy += weight * half * d.d2.dot(d.d2);
        }
    }
    Ok(energy)
}

/// Fair a [`NurbsCurve`] by minimizing bending energy under `options.boundary` and
/// `options.delta_max`.
pub fn fair_curve(
    curve: &NurbsCurve,
    options: &FairCurveOptions,
) -> Result<FairCurveReport, KernelError> {
    curve.validate().map_err(|_| KernelError::Degenerate {
        what: "curve is not a well-formed rational B-spline curve",
    })?;
    if !options.delta_max.is_finite() || options.delta_max <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "fair_curve delta_max must be finite and strictly positive",
        });
    }
    if !options.smoothing_weight.is_finite() || options.smoothing_weight < 0.0 {
        return Err(KernelError::Degenerate {
            what: "fair_curve smoothing_weight must be finite and non-negative",
        });
    }
    if curve.degree < 2 {
        return Err(KernelError::Degenerate {
            what: "fair_curve requires a curve of degree at least 2",
        });
    }
    let n = curve.control.len();
    let locked = options.boundary.locked_rings();
    if n < options.boundary.min_control_points() || 2 * locked >= n {
        return Err(KernelError::Degenerate {
            what: "fair_curve lacks sufficient interior control points for the requested boundary constraint",
        });
    }

    let initial_energy = curve_bending_energy(curve)?;
    let initial_curvature_tv = curve_comb_total_variation(curve);

    let free_indices: Vec<usize> = (locked..(n - locked)).collect();
    let m = free_indices.len();

    // Assemble exact bending Gram matrix H[i][j] = ∫ R_i''(t) R_j''(t) dt (exact for polynomial
    // and fixed-weight rational NURBS curves because C''(t) = Σ R_i''(t) P_i is linear in P_i).
    let h_full = assemble_curve_bending_gram(curve);
    let mut h_ff = vec![vec![0.0; m]; m];
    let mut g_rhs = [vec![0.0; m], vec![0.0; m], vec![0.0; m]];
    let mut trace = 0.0_f64;

    for (fi, &gi) in free_indices.iter().enumerate() {
        trace += h_full[gi][gi];
        for (fj, &gj) in free_indices.iter().enumerate() {
            h_ff[fi][fj] = h_full[gi][gj];
        }
        let mut gx = 0.0;
        let mut gy = 0.0;
        let mut gz = 0.0;
        for j in 0..n {
            let hij = h_full[gi][j];
            if hij == 0.0 {
                continue;
            }
            let pj = curve.control[j];
            gx += hij * pj.x;
            gy += hij * pj.y;
            gz += hij * pj.z;
        }
        g_rhs[0][fi] = -gx;
        g_rhs[1][fi] = -gy;
        g_rhs[2][fi] = -gz;
    }

    let eval_params = dense_curve_eval_params(curve);
    let orig_samples: Vec<Point3> = eval_params.iter().map(|&t| curve.point_at(t)).collect();

    let base_lambda = options.smoothing_weight + (trace / m as f64).max(1.0) * 1e-10;
    let mut point_penalties = vec![base_lambda; m];
    let max_iters = options.max_iterations.max(1);
    let mut best_curve = curve.clone();
    let mut best_energy = initial_energy;
    let mut best_dev = 0.0;
    let mut iterations = 0usize;

    for iter in 0..max_iters {
        iterations = iter + 1;
        let mut a = h_ff.clone();
        for fi in 0..m {
            a[fi][fi] += point_penalties[fi];
        }
        let Some(deltas) = cholesky_solve_multi(&a, &g_rhs) else {
            for slot in &mut point_penalties {
                *slot = (*slot * 10.0).max(1e-6);
            }
            continue;
        };

        let mut candidate_ctrl = curve.control.clone();
        let mut max_cp_shift = 0.0_f64;
        for (fi, &gi) in free_indices.iter().enumerate() {
            let dx = deltas[0][fi];
            let dy = deltas[1][fi];
            let dz = deltas[2][fi];
            let shift = (dx * dx + dy * dy + dz * dz).sqrt();
            max_cp_shift = max_cp_shift.max(shift);
            candidate_ctrl[gi] = Point3::new(
                curve.control[gi].x + dx,
                curve.control[gi].y + dy,
                curve.control[gi].z + dz,
            );
        }

        if max_cp_shift <= 1e-14 {
            break;
        }

        // First try binary line-search directly toward the unconstrained variational solution.
        let (feasible_ctrl, dev, energy) = line_search_curve(
            curve,
            &best_curve.control,
            &candidate_ctrl,
            &eval_params,
            &orig_samples,
            options.delta_max,
        )?;
        if energy < best_energy {
            best_energy = energy;
            best_dev = dev;
            best_curve = NurbsCurve::new(
                curve.degree,
                feasible_ctrl,
                curve.weights.clone(),
                curve.knots.clone(),
            )
            .map_err(|_| KernelError::Degenerate {
                what: "faired curve failed spline validation",
            })?;
        }

        // Also test radially-clamped per-control-point projection (`||P_i - P_0,i|| <= delta_max`)
        // so non-saturated coordinates/regions continue relaxing even when one point hits delta_max.
        let mut clamped_ctrl = candidate_ctrl.clone();
        let mut any_clamped = false;
        for &gi in &free_indices {
            let p0 = curve.control[gi];
            let p1 = clamped_ctrl[gi];
            let dist = p0.distance(p1);
            if dist > options.delta_max {
                let s = options.delta_max / dist;
                clamped_ctrl[gi] = Point3::new(
                    p0.x + (p1.x - p0.x) * s,
                    p0.y + (p1.y - p0.y) * s,
                    p0.z + (p1.z - p0.z) * s,
                );
                any_clamped = true;
            }
        }
        if any_clamped {
            let (proj_ctrl, proj_dev, proj_energy) = line_search_curve(
                curve,
                &best_curve.control,
                &clamped_ctrl,
                &eval_params,
                &orig_samples,
                options.delta_max,
            )?;
            if proj_energy < best_energy {
                best_energy = proj_energy;
                best_dev = proj_dev;
                best_curve = NurbsCurve::new(
                    curve.degree,
                    proj_ctrl,
                    curve.weights.clone(),
                    curve.knots.clone(),
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "projected faired curve failed spline validation",
                })?;
            }
        }

        let full_curve = NurbsCurve::new(
            curve.degree,
            candidate_ctrl.clone(),
            curve.weights.clone(),
            curve.knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "candidate faired curve failed spline validation",
        })?;
        let full_dev = max_curve_deviation(&full_curve, &eval_params, &orig_samples);
        if full_dev <= options.delta_max {
            break;
        }

        let mut reweighted = false;
        for (fi, &gi) in free_indices.iter().enumerate() {
            let shift = curve.control[gi].distance(candidate_ctrl[gi]);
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

    let final_curvature_tv = curve_comb_total_variation(&best_curve);
    Ok(FairCurveReport {
        curve: best_curve,
        initial_energy,
        final_energy: best_energy,
        max_deviation: best_dev,
        initial_curvature_tv,
        final_curvature_tv,
        iterations,
    })
}

fn assemble_curve_bending_gram(curve: &NurbsCurve) -> Vec<Vec<f64>> {
    let n = curve.control.len();
    let p = curve.degree;
    let mut h = vec![vec![0.0; n]; n];
    for (a, b) in knot_spans(&curve.knots, p, n) {
        let half = 0.5 * (b - a);
        let mid = 0.5 * (a + b);
        for (&node, &weight) in GAUSS6_NODES.iter().zip(&GAUSS6_WEIGHTS) {
            let t = mid + half * node;
            let span = find_span(&curve.knots, p, n, t);
            let (_, _, r2) = rational_curve_basis_d2(&curve.knots, &curve.weights, p, span, t);
            let w_quad = weight * half;
            for i in 0..=p {
                let gi = span - p + i;
                for j in 0..=p {
                    let gj = span - p + j;
                    h[gi][gj] += w_quad * r2[i] * r2[j];
                }
            }
        }
    }
    h
}

fn dense_curve_eval_params(curve: &NurbsCurve) -> Vec<f64> {
    let mut params = Vec::new();
    let spans = knot_spans(&curve.knots, curve.degree, curve.control.len());
    const SAMPLES_PER_SPAN: usize = 16;
    for (idx, (a, b)) in spans.iter().enumerate() {
        let start = usize::from(idx > 0);
        for s in start..=SAMPLES_PER_SPAN {
            params.push(a + (b - a) * (s as f64 / SAMPLES_PER_SPAN as f64));
        }
    }
    params
}

fn max_curve_deviation(curve: &NurbsCurve, params: &[f64], orig_samples: &[Point3]) -> f64 {
    params
        .iter()
        .zip(orig_samples)
        .map(|(&t, &orig)| curve.point_at(t).distance(orig))
        .fold(0.0_f64, f64::max)
}

fn line_search_curve(
    orig: &NurbsCurve,
    base_ctrl: &[Point3],
    target_ctrl: &[Point3],
    params: &[f64],
    orig_samples: &[Point3],
    delta_max: f64,
) -> Result<(Vec<Point3>, f64, f64), KernelError> {
    let blend = |alpha: f64| -> Vec<Point3> {
        base_ctrl
            .iter()
            .zip(target_ctrl)
            .map(|(p0, p1)| {
                Point3::new(
                    p0.x + alpha * (p1.x - p0.x),
                    p0.y + alpha * (p1.y - p0.y),
                    p0.z + alpha * (p1.z - p0.z),
                )
            })
            .collect()
    };

    let eval_alpha = |alpha: f64| -> Result<(Vec<Point3>, f64, f64), KernelError> {
        let ctrl = blend(alpha);
        let c = NurbsCurve::new(
            orig.degree,
            ctrl.clone(),
            orig.weights.clone(),
            orig.knots.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "line-search curve failed validation",
        })?;
        let dev = max_curve_deviation(&c, params, orig_samples);
        let energy = curve_bending_energy(&c)?;
        Ok((ctrl, dev, energy))
    };

    let (ctrl1, dev1, e1) = eval_alpha(1.0)?;
    if dev1 <= delta_max {
        return Ok((ctrl1, dev1, e1));
    }

    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    let mut best = eval_alpha(0.0)?;
    let safe_limit = delta_max * (1.0 - 1e-12);

    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        let (ctrl, dev, energy) = eval_alpha(mid)?;
        if dev <= safe_limit {
            lo = mid;
            best = (ctrl, dev, energy);
        } else {
            hi = mid;
        }
    }
    Ok(best)
}

/// Build a validated `BodyKind::Wire` carrying a single NURBS curve edge.
pub fn curve_to_wire_body(curve: &NurbsCurve, tolerance: Tolerance) -> Result<Body, KernelError> {
    curve.validate().map_err(|_| KernelError::Degenerate {
        what: "curve is not a well-formed NURBS curve",
    })?;
    let [t0, t1] = curve.domain();
    let p0 = curve.point_at(t0);
    let p1 = curve.point_at(t1);
    let mut builder = Builder::new();
    let v0 = builder.id();
    let v1 = if p0.distance(p1) <= tolerance.linear() {
        v0
    } else {
        builder.id()
    };
    let mut vertices = vec![Vertex {
        id: v0,
        point: p0,
        tolerance,
    }];
    if v1 != v0 {
        vertices.push(Vertex {
            id: v1,
            point: p1,
            tolerance,
        });
    }
    let edge_id = builder.id();
    let body = Body {
        id: builder.id(),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        edges: vec![Edge {
            id: edge_id,
            curve: CurveRef(0),
            vertices: [v0, v1],
            tolerance,
        }],
        vertices,
        surfaces: Vec::new(),
        curves: vec![CurveDef::Nurbs(curve.clone())],
        tolerance,
    };
    crate::validate::validate(&body)
        .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
    Ok(body)
}

/// Evaluate exact curvature comb total variation `Σ |κ_{k+1} - κ_k|` along a single NURBS curve
/// via `cadio_kernel::curvature_comb::sample_edge_comb`.
pub(crate) fn curve_comb_total_variation(curve: &NurbsCurve) -> f64 {
    let Ok(body) = curve_to_wire_body(curve, Tolerance::default()) else {
        return 0.0;
    };
    let Some(edge_id) = body.edges.first().map(|e| e.id) else {
        return 0.0;
    };
    let opts = CurvatureCombOptions {
        samples: 64,
        include_faces: false,
        include_edges: true,
        ..CurvatureCombOptions::default()
    };
    let Ok(comb) = sample_edge_comb(&body, edge_id, &opts) else {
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

//! Certified point-wise deviation upper bounds for NURBS curves and surfaces sharing fixed
//! degree, knot vector(s), and strictly positive weights.
//!
//! Because `C(t) - C_0(t) = Σ R_i(t) (P_i - P_{0,i})` with `R_i(t) >= 0` and `Σ R_i(t) = 1`, the
//! displacement field is itself a rational B-spline with homogeneous control points
//! `(w_i ΔP_i, w_i)` and strictly positive weights. Extracting its exact rational Bézier segments
//! via homogeneous Boehm knot insertion and subdividing via homogeneous de Casteljau provides a
//! mathematically certified convex-hull upper bound `sup ||C - C_0|| <= ub` that converges
//! quadratically (`O(4^-d)`) to the exact continuous supremum.

use cadio_model::{NurbsCurve, NurbsSurface, Point3};

use super::find_span;

const CURVE_MAX_SUBDIV_DEPTH: usize = 14;
const CURVE_MAX_NODES: usize = 8192;
const SURFACE_MAX_SUBDIV_DEPTH: usize = 10;
const SURFACE_MAX_NODES: usize = 8192;

#[inline]
fn homog_norm(h: [f64; 4]) -> f64 {
    let w = h[3];
    if !w.is_finite() || w <= f64::MIN_POSITIVE {
        return f64::INFINITY;
    }
    (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt() / w
}

#[inline]
fn lerp4(a: [f64; 4], b: [f64; 4], alpha: f64) -> [f64; 4] {
    let om = 1.0 - alpha;
    [
        om * a[0] + alpha * b[0],
        om * a[1] + alpha * b[1],
        om * a[2] + alpha * b[2],
        om * a[3] + alpha * b[3],
    ]
}

fn collect_missing_interior_knots(knots: &[f64], degree: usize, n_ctrl: usize) -> Vec<f64> {
    let a = knots[degree];
    let b = knots[n_ctrl];
    let mut insertions = Vec::new();
    let mut idx = degree + 1;
    while idx < n_ctrl {
        let val = knots[idx];
        let mut count = 1usize;
        while idx + count < n_ctrl && (knots[idx + count] - val).abs() <= 1e-14 {
            count += 1;
        }
        if val > a + 1e-14 && val < b - 1e-14 && count < degree {
            for _ in 0..(degree - count) {
                insertions.push(val);
            }
        }
        idx += count;
    }
    insertions
}

fn insert_knot_1d_homog(knots: &mut Vec<f64>, degree: usize, pts: &mut Vec<[f64; 4]>, t: f64) {
    let n = pts.len();
    let k = find_span(knots, degree, n, t);
    let mut next_pts = Vec::with_capacity(n + 1);
    for i in 0..=n {
        if i <= k - degree {
            next_pts.push(pts[i]);
        } else if i <= k {
            let denom = knots[i + degree] - knots[i];
            let alpha = if denom.abs() > f64::MIN_POSITIVE {
                ((t - knots[i]) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            next_pts.push(lerp4(pts[i - 1], pts[i], alpha));
        } else {
            next_pts.push(pts[i - 1]);
        }
    }
    knots.insert(k + 1, t);
    *pts = next_pts;
}

fn decompose_curve_diff_to_bezier(
    orig: &NurbsCurve,
    candidate_ctrl: &[Point3],
) -> Vec<Vec<[f64; 4]>> {
    let p = orig.degree;
    let mut work_knots = orig.knots.clone();
    let mut work_pts: Vec<[f64; 4]> = orig
        .control
        .iter()
        .zip(candidate_ctrl)
        .zip(&orig.weights)
        .map(|((p0, p1), &w)| [(p1.x - p0.x) * w, (p1.y - p0.y) * w, (p1.z - p0.z) * w, w])
        .collect();

    let insertions = collect_missing_interior_knots(&work_knots, p, work_pts.len());
    for t in insertions {
        insert_knot_1d_homog(&mut work_knots, p, &mut work_pts, t);
    }

    let n = work_pts.len();
    let mut segments = Vec::new();
    for s in p..n {
        if work_knots[s + 1] - work_knots[s] > 1e-14 {
            segments.push(work_pts[(s - p)..=s].to_vec());
        }
    }
    segments
}

fn split_bezier_1d(pts: &[[f64; 4]]) -> (Vec<[f64; 4]>, Vec<[f64; 4]>) {
    let p = pts.len() - 1;
    let mut tri = pts.to_vec();
    let mut left = Vec::with_capacity(p + 1);
    let mut right = vec![[0.0; 4]; p + 1];
    left.push(tri[0]);
    right[p] = tri[p];
    for r in 1..=p {
        for i in 0..=(p - r) {
            tri[i] = [
                0.5 * (tri[i][0] + tri[i + 1][0]),
                0.5 * (tri[i][1] + tri[i + 1][1]),
                0.5 * (tri[i][2] + tri[i + 1][2]),
                0.5 * (tri[i][3] + tri[i + 1][3]),
            ];
        }
        left.push(tri[0]);
        right[p - r] = tri[p - r];
    }
    (left, right)
}

#[inline]
fn bezier_1d_upper_bound(seg: &[[f64; 4]]) -> f64 {
    seg.iter().map(|&h| homog_norm(h)).fold(0.0_f64, f64::max)
}

/// Certify whether `sup_{t in domain} ||C(candidate_ctrl)(t) - orig(t)|| <= limit`.
///
/// Returns `(true, certified_ub)` with `certified_ub <= limit` only when every point on the
/// entire curve is mathematically proven to lie within `limit` of `orig`. Returns `(false, bound)`
/// if any point exceeds `limit` or if subdivision could not certify the segment within budget.
pub(super) fn certified_curve_deviation_within(
    orig: &NurbsCurve,
    candidate_ctrl: &[Point3],
    limit: f64,
) -> (bool, f64) {
    let global_ub = orig
        .control
        .iter()
        .zip(candidate_ctrl)
        .map(|(a, b)| a.distance(*b))
        .fold(0.0_f64, f64::max);
    if global_ub <= limit {
        return (true, global_ub);
    }

    let segments = decompose_curve_diff_to_bezier(orig, candidate_ctrl);
    let mut stack: Vec<(Vec<[f64; 4]>, usize)> =
        segments.into_iter().map(|seg| (seg, 0usize)).collect();
    let mut worst_ub = 0.0_f64;
    let mut nodes = 0usize;

    while let Some((seg, depth)) = stack.pop() {
        let ub = bezier_1d_upper_bound(&seg);
        if ub <= limit {
            worst_ub = worst_ub.max(ub);
            continue;
        }
        let end0 = homog_norm(seg[0]);
        if end0 > limit {
            return (false, end0);
        }
        let end1 = homog_norm(seg[seg.len() - 1]);
        if end1 > limit {
            return (false, end1);
        }
        let (left, right) = split_bezier_1d(&seg);
        let mid_val = homog_norm(left[left.len() - 1]);
        if mid_val > limit {
            return (false, mid_val);
        }
        if depth >= CURVE_MAX_SUBDIV_DEPTH || nodes >= CURVE_MAX_NODES {
            return (false, ub);
        }
        nodes += 2;
        stack.push((right, depth + 1));
        stack.push((left, depth + 1));
    }

    (true, worst_ub)
}

/// Tighten a certified upper bound on `sup_t ||C(candidate_ctrl)(t) - orig(t)||` for reporting.
///
/// The returned value is always a valid certified upper bound `>= exact sup` and `<= prev_ub`.
pub(super) fn tighten_curve_deviation_bound(
    orig: &NurbsCurve,
    candidate_ctrl: &[Point3],
    prev_ub: f64,
) -> f64 {
    let segments = decompose_curve_diff_to_bezier(orig, candidate_ctrl);
    if segments.is_empty() {
        return 0.0;
    }
    let mut lb = 0.0_f64;
    let mut stack: Vec<(Vec<[f64; 4]>, usize)> = Vec::with_capacity(segments.len() * 2);
    for seg in segments {
        lb = lb
            .max(homog_norm(seg[0]))
            .max(homog_norm(seg[seg.len() - 1]));
        stack.push((seg, 0));
    }

    let mut certified_ub = lb;
    let mut nodes = 0usize;
    while let Some((seg, depth)) = stack.pop() {
        let ub = bezier_1d_upper_bound(&seg);
        let tol = 1e-6 * lb.max(1e-6);
        if ub <= lb + tol || depth >= 12 || nodes >= CURVE_MAX_NODES {
            certified_ub = certified_ub.max(ub);
            continue;
        }
        let (left, right) = split_bezier_1d(&seg);
        lb = lb.max(homog_norm(left[left.len() - 1]));
        nodes += 2;
        stack.push((right, depth + 1));
        stack.push((left, depth + 1));
    }
    certified_ub.min(prev_ub)
}

fn decompose_surface_diff_to_bezier(
    orig: &NurbsSurface,
    candidate_ctrl: &[Vec<Point3>],
) -> Vec<Vec<Vec<[f64; 4]>>> {
    let pu = orig.degree_u;
    let pv = orig.degree_v;
    let nu = orig.control.len();
    let nv = orig.control[0].len();

    let mut grid: Vec<Vec<[f64; 4]>> = (0..nu)
        .map(|i| {
            (0..nv)
                .map(|j| {
                    let p0 = orig.control[i][j];
                    let p1 = candidate_ctrl[i][j];
                    let w = orig.weights[i][j];
                    [(p1.x - p0.x) * w, (p1.y - p0.y) * w, (p1.z - p0.z) * w, w]
                })
                .collect()
        })
        .collect();

    // 1. Insert interior U knots to multiplicity `pu` across every column.
    let mut knots_u = orig.knots_u.clone();
    let u_insertions = collect_missing_interior_knots(&knots_u, pu, nu);
    for u in u_insertions {
        let cur_nu = grid.len();
        let k = find_span(&knots_u, pu, cur_nu, u);
        let mut next_grid = Vec::with_capacity(cur_nu + 1);
        for i in 0..=cur_nu {
            if i <= k - pu {
                next_grid.push(grid[i].clone());
            } else if i <= k {
                let denom = knots_u[i + pu] - knots_u[i];
                let alpha = if denom.abs() > f64::MIN_POSITIVE {
                    ((u - knots_u[i]) / denom).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let row: Vec<[f64; 4]> = (0..nv)
                    .map(|j| lerp4(grid[i - 1][j], grid[i][j], alpha))
                    .collect();
                next_grid.push(row);
            } else {
                next_grid.push(grid[i - 1].clone());
            }
        }
        knots_u.insert(k + 1, u);
        grid = next_grid;
    }

    // 2. Insert interior V knots to multiplicity `pv` across every row.
    let mut knots_v = orig.knots_v.clone();
    let v_insertions = collect_missing_interior_knots(&knots_v, pv, nv);
    for v in v_insertions {
        let cur_nv = grid[0].len();
        let k = find_span(&knots_v, pv, cur_nv, v);
        for row in &mut grid {
            let mut next_row = Vec::with_capacity(cur_nv + 1);
            for j in 0..=cur_nv {
                if j <= k - pv {
                    next_row.push(row[j]);
                } else if j <= k {
                    let denom = knots_v[j + pv] - knots_v[j];
                    let alpha = if denom.abs() > f64::MIN_POSITIVE {
                        ((v - knots_v[j]) / denom).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    next_row.push(lerp4(row[j - 1], row[j], alpha));
                } else {
                    next_row.push(row[j - 1]);
                }
            }
            *row = next_row;
        }
        knots_v.insert(k + 1, v);
    }

    let final_nu = grid.len();
    let final_nv = grid[0].len();
    let mut u_ends = Vec::new();
    for su in pu..final_nu {
        if knots_u[su + 1] - knots_u[su] > 1e-14 {
            u_ends.push(su);
        }
    }
    let mut v_ends = Vec::new();
    for sv in pv..final_nv {
        if knots_v[sv + 1] - knots_v[sv] > 1e-14 {
            v_ends.push(sv);
        }
    }

    let mut patches = Vec::with_capacity(u_ends.len() * v_ends.len());
    for &su in &u_ends {
        for &sv in &v_ends {
            let mut patch = Vec::with_capacity(pu + 1);
            for row in &grid[(su - pu)..=su] {
                patch.push(row[(sv - pv)..=sv].to_vec());
            }
            patches.push(patch);
        }
    }
    patches
}

type BezierPatch2d = Vec<Vec<[f64; 4]>>;

fn split_bezier_2d(patch: &[Vec<[f64; 4]>]) -> [BezierPatch2d; 4] {
    let nu = patch.len();
    let nv = patch[0].len();

    let mut u_low = vec![vec![[0.0; 4]; nv]; nu];
    let mut u_high = vec![vec![[0.0; 4]; nv]; nu];
    let mut col_buf = vec![[0.0; 4]; nu];
    for j in 0..nv {
        for i in 0..nu {
            col_buf[i] = patch[i][j];
        }
        let (l, r) = split_bezier_1d(&col_buf);
        for i in 0..nu {
            u_low[i][j] = l[i];
            u_high[i][j] = r[i];
        }
    }

    let mut q00 = Vec::with_capacity(nu);
    let mut q01 = Vec::with_capacity(nu);
    for row in &u_low {
        let (l, r) = split_bezier_1d(row);
        q00.push(l);
        q01.push(r);
    }

    let mut q10 = Vec::with_capacity(nu);
    let mut q11 = Vec::with_capacity(nu);
    for row in &u_high {
        let (l, r) = split_bezier_1d(row);
        q10.push(l);
        q11.push(r);
    }

    [q00, q01, q10, q11]
}

#[inline]
fn bezier_2d_upper_bound(patch: &[Vec<[f64; 4]>]) -> f64 {
    let mut worst = 0.0_f64;
    for row in patch {
        for &h in row {
            worst = worst.max(homog_norm(h));
        }
    }
    worst
}

#[inline]
fn bezier_2d_corner_max(patch: &[Vec<[f64; 4]>]) -> f64 {
    let nu = patch.len() - 1;
    let nv = patch[0].len() - 1;
    homog_norm(patch[0][0])
        .max(homog_norm(patch[0][nv]))
        .max(homog_norm(patch[nu][0]))
        .max(homog_norm(patch[nu][nv]))
}

/// Certify whether `sup_{(u, v) in domain} ||S(candidate_ctrl)(u, v) - orig(u, v)|| <= limit`.
///
/// Returns `(true, certified_ub)` with `certified_ub <= limit` only when every point on the
/// entire surface is mathematically proven to lie within `limit` of `orig`.
pub(super) fn certified_surface_deviation_within(
    orig: &NurbsSurface,
    candidate_ctrl: &[Vec<Point3>],
    limit: f64,
) -> (bool, f64) {
    let mut global_ub = 0.0_f64;
    for (r0, r1) in orig.control.iter().zip(candidate_ctrl) {
        for (p0, p1) in r0.iter().zip(r1) {
            global_ub = global_ub.max(p0.distance(*p1));
        }
    }
    if global_ub <= limit {
        return (true, global_ub);
    }

    let patches = decompose_surface_diff_to_bezier(orig, candidate_ctrl);
    let mut stack: Vec<(BezierPatch2d, usize)> = patches.into_iter().map(|p| (p, 0usize)).collect();
    let mut worst_ub = 0.0_f64;
    let mut nodes = 0usize;

    while let Some((patch, depth)) = stack.pop() {
        let ub = bezier_2d_upper_bound(&patch);
        if ub <= limit {
            worst_ub = worst_ub.max(ub);
            continue;
        }
        let corners = bezier_2d_corner_max(&patch);
        if corners > limit {
            return (false, corners);
        }
        let [q00, q01, q10, q11] = split_bezier_2d(&patch);
        let nu = q00.len() - 1;
        let nv = q00[0].len() - 1;
        let mid_max = homog_norm(q00[nu][nv])
            .max(homog_norm(q00[0][nv]))
            .max(homog_norm(q00[nu][0]))
            .max(homog_norm(q10[nu][nv]))
            .max(homog_norm(q01[nu][nv]));
        if mid_max > limit {
            return (false, mid_max);
        }
        if depth >= SURFACE_MAX_SUBDIV_DEPTH || nodes >= SURFACE_MAX_NODES {
            return (false, ub);
        }
        nodes += 4;
        stack.push((q11, depth + 1));
        stack.push((q10, depth + 1));
        stack.push((q01, depth + 1));
        stack.push((q00, depth + 1));
    }

    (true, worst_ub)
}

/// Tighten a certified upper bound on `sup_{(u, v)} ||S(candidate_ctrl) - orig||` for reporting.
pub(super) fn tighten_surface_deviation_bound(
    orig: &NurbsSurface,
    candidate_ctrl: &[Vec<Point3>],
    prev_ub: f64,
) -> f64 {
    let patches = decompose_surface_diff_to_bezier(orig, candidate_ctrl);
    if patches.is_empty() {
        return 0.0;
    }
    let mut lb = 0.0_f64;
    let mut stack: Vec<(BezierPatch2d, usize)> = Vec::with_capacity(patches.len() * 4);
    for patch in patches {
        lb = lb.max(bezier_2d_corner_max(&patch));
        stack.push((patch, 0));
    }

    let mut certified_ub = lb;
    let mut nodes = 0usize;
    while let Some((patch, depth)) = stack.pop() {
        let ub = bezier_2d_upper_bound(&patch);
        let tol = 1e-5 * lb.max(1e-6);
        if ub <= lb + tol || depth >= 8 || nodes >= SURFACE_MAX_NODES {
            certified_ub = certified_ub.max(ub);
            continue;
        }
        let [q00, q01, q10, q11] = split_bezier_2d(&patch);
        let nu = q00.len() - 1;
        let nv = q00[0].len() - 1;
        lb = lb
            .max(homog_norm(q00[nu][nv]))
            .max(homog_norm(q00[0][nv]))
            .max(homog_norm(q00[nu][0]))
            .max(homog_norm(q10[nu][nv]))
            .max(homog_norm(q01[nu][nv]));
        nodes += 4;
        stack.push((q11, depth + 1));
        stack.push((q10, depth + 1));
        stack.push((q01, depth + 1));
        stack.push((q00, depth + 1));
    }
    certified_ub.min(prev_ub)
}

use super::*;
use crate::nurbs_ops;
use crate::spatial::Aabb3;

// ---------------------------------------------------------------------------------------------
// Dual-tree Bezier / knot-span bounding-box subdivision seeding
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
struct SubPatch {
    surface: Option<NurbsSurface>,
    domain: Domain,
    bounds: Aabb3,
    flat: bool,
}

pub(super) fn control_net_aabb(patch: &NurbsSurface) -> Aabb3 {
    let mut low = Point3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut high = Point3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    for row in &patch.control {
        for p in row {
            low.x = low.x.min(p.x);
            low.y = low.y.min(p.y);
            low.z = low.z.min(p.z);
            high.x = high.x.max(p.x);
            high.y = high.y.max(p.y);
            high.z = high.z.max(p.z);
        }
    }
    if low.x.is_finite() {
        Aabb3::new(low, high)
    } else {
        Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0))
    }
}

pub(super) fn clip_nurbs_to_domain(patch: &NurbsSurface, domain: Domain) -> NurbsSurface {
    let ([pu0, pu1], [pv0, pv1]) = patch.domain();
    let mut out = patch.clone();
    let eps_u = (pu1 - pu0).abs() * 1e-11;
    let eps_v = (pv1 - pv0).abs() * 1e-11;
    if domain.u0 > pu0 + eps_u
        && domain.u0 < pu1 - eps_u
        && let Ok((_, right)) = nurbs_ops::split_surface_u(&out, domain.u0)
    {
        out = right;
    }
    let ([cu0, cu1], _) = out.domain();
    if domain.u1 > cu0 + eps_u
        && domain.u1 < cu1 - eps_u
        && let Ok((left, _)) = nurbs_ops::split_surface_u(&out, domain.u1)
    {
        out = left;
    }
    let (_, [cv0, cv1]) = out.domain();
    if domain.v0 > cv0 + eps_v
        && domain.v0 < cv1 - eps_v
        && let Ok((_, top)) = nurbs_ops::split_surface_v(&out, domain.v0)
    {
        out = top;
    }
    let (_, [cv0, cv1]) = out.domain();
    if domain.v1 > cv0 + eps_v
        && domain.v1 < cv1 - eps_v
        && let Ok((bottom, _)) = nurbs_ops::split_surface_v(&out, domain.v1)
    {
        out = bottom;
    }
    out
}

fn subpatch_from_nurbs(patch: NurbsSurface, tolerance: Tolerance) -> SubPatch {
    let ([u0, u1], [v0, v1]) = patch.domain();
    let domain = Domain::new(u0, u1, v0, v1);
    let raw_bounds = control_net_aabb(&patch);
    let diag = raw_bounds.diagonal();
    let flat = control_net_flatness(&patch) <= (diag * 0.02).max(tolerance.linear() * 8.0);
    SubPatch {
        surface: Some(patch),
        domain,
        bounds: raw_bounds.expanded(tolerance.linear() * 4.0),
        flat,
    }
}

fn subpatch_from_eval(surface: &SurfaceDef, domain: Domain, tolerance: Tolerance) -> SubPatch {
    let raw = patch_bounds(surface, domain)
        .unwrap_or_else(|| Aabb3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 0.0)));
    let margin = tolerance.linear() * 4.0 + 0.04 * raw.diagonal();
    SubPatch {
        surface: None,
        domain,
        bounds: raw.expanded(margin),
        flat: false,
    }
}

fn control_net_flatness(patch: &NurbsSurface) -> f64 {
    let rows = patch.control.len();
    let cols = patch.control.first().map_or(0, Vec::len);
    if rows < 2 || cols < 2 {
        return 0.0;
    }
    let c00 = Vector3::from(patch.control[0][0]);
    let c10 = Vector3::from(patch.control[rows - 1][0]);
    let c01 = Vector3::from(patch.control[0][cols - 1]);
    let c11 = Vector3::from(patch.control[rows - 1][cols - 1]);
    let mut worst = 0.0_f64;
    for (i, row) in patch.control.iter().enumerate() {
        let su = i as f64 / (rows - 1) as f64;
        for (j, p) in row.iter().enumerate() {
            let sv = j as f64 / (cols - 1) as f64;
            let bilinear = c00 * ((1.0 - su) * (1.0 - sv))
                + c10 * (su * (1.0 - sv))
                + c01 * ((1.0 - su) * sv)
                + c11 * (su * sv);
            let dev = (Vector3::from(*p) - bilinear).length();
            worst = worst.max(dev);
        }
    }
    worst
}

fn split_subpatch(
    sub: &SubPatch,
    parent: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<(SubPatch, SubPatch)> {
    let du_len = sub.domain.u1 - sub.domain.u0;
    let dv_len = sub.domain.v1 - sub.domain.v0;
    let u_mid = 0.5 * (sub.domain.u0 + sub.domain.u1);
    let v_mid = 0.5 * (sub.domain.v0 + sub.domain.v1);
    let p_u0 = parent.eval(sub.domain.u0, v_mid).point;
    let p_u1 = parent.eval(sub.domain.u1, v_mid).point;
    let p_v0 = parent.eval(u_mid, sub.domain.v0).point;
    let p_v1 = parent.eval(u_mid, sub.domain.v1).point;
    let span_u = p_u0
        .distance(p_u1)
        .max(parent.eval(u_mid, v_mid).du.length() * du_len);
    let span_v = p_v0
        .distance(p_v1)
        .max(parent.eval(u_mid, v_mid).dv.length() * dv_len);

    let split_u = span_u >= span_v;
    if let Some(nurbs) = &sub.surface {
        if split_u {
            let knot =
                interior_split_knot(&nurbs.knots_u, sub.domain.u0, sub.domain.u1).unwrap_or(u_mid);
            if let Ok((left, right)) = nurbs_ops::split_surface_u(nurbs, knot) {
                return Some((
                    subpatch_from_nurbs(left, tolerance),
                    subpatch_from_nurbs(right, tolerance),
                ));
            }
        } else {
            let knot =
                interior_split_knot(&nurbs.knots_v, sub.domain.v0, sub.domain.v1).unwrap_or(v_mid);
            if let Ok((left, right)) = nurbs_ops::split_surface_v(nurbs, knot) {
                return Some((
                    subpatch_from_nurbs(left, tolerance),
                    subpatch_from_nurbs(right, tolerance),
                ));
            }
        }
    }
    if split_u {
        let d0 = Domain::new(sub.domain.u0, u_mid, sub.domain.v0, sub.domain.v1);
        let d1 = Domain::new(u_mid, sub.domain.u1, sub.domain.v0, sub.domain.v1);
        Some((
            subpatch_from_eval(parent, d0, tolerance),
            subpatch_from_eval(parent, d1, tolerance),
        ))
    } else {
        let d0 = Domain::new(sub.domain.u0, sub.domain.u1, sub.domain.v0, v_mid);
        let d1 = Domain::new(sub.domain.u0, sub.domain.u1, v_mid, sub.domain.v1);
        Some((
            subpatch_from_eval(parent, d0, tolerance),
            subpatch_from_eval(parent, d1, tolerance),
        ))
    }
}

fn interior_split_knot(knots: &[f64], low: f64, high: f64) -> Option<f64> {
    let mid = 0.5 * (low + high);
    let margin = (high - low) * 1e-4;
    let mut best: Option<(f64, f64)> = None;
    for &k in knots {
        if k > low + margin && k < high - margin {
            let dist = (k - mid).abs();
            if best.is_none_or(|(d, _)| dist < d) {
                best = Some((dist, k));
            }
        }
    }
    best.map(|(_, k)| k)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn dual_tree_seeds(
    surf_a: &SurfaceDef,
    clipped_a: &NurbsSurface,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    clipped_b: &NurbsSurface,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
    scale: f64,
) -> (Vec<Params>, Vec<Point3>) {
    let root_a = subpatch_from_nurbs(clipped_a.clone(), tolerance);
    let root_b = subpatch_from_nurbs(clipped_b.clone(), tolerance);

    // Pre-split once along each axis so closed interior loops centered at the patch midpoint
    // always produce distinct quadrant seeds even on a single Bezier span.
    let initial_a = initial_subpatches(root_a, surf_a, tolerance);
    let initial_b = initial_subpatches(root_b, surf_b, tolerance);

    let mut seeds = Vec::new();
    let mut overlap_points = Vec::new();
    let mut visits = 0usize;

    for pa in &initial_a {
        for pb in &initial_b {
            if !pa.bounds.intersects(&pb.bounds) {
                continue;
            }
            subdivide_pair(
                pa,
                pb,
                0,
                &mut visits,
                surf_a,
                domain_a,
                period_a,
                surf_b,
                domain_b,
                period_b,
                tolerance,
                scale,
                &mut seeds,
                &mut overlap_points,
            );
        }
    }

    seeds.sort_by(|left, right| compare_params(*left, *right));
    seeds.dedup_by(|left, right| {
        near_nurbs_params(*left, *right, domain_a, period_a, domain_b, period_b)
    });
    // Trace from interior seeds first, retaining boundary seeds for curves that only graze trims.
    seeds.sort_by_key(|seed| {
        let on_boundary = |val: f64, lo: f64, hi: f64, per: Option<f64>| {
            per.is_none() && ((val - lo).abs() <= 1e-11 || (val - hi).abs() <= 1e-11)
        };
        on_boundary(seed.get(U_A), domain_a.u0, domain_a.u1, period_a.0)
            || on_boundary(seed.get(V_A), domain_a.v0, domain_a.v1, period_a.1)
            || on_boundary(seed.get(U_B), domain_b.u0, domain_b.u1, period_b.0)
            || on_boundary(seed.get(V_B), domain_b.v0, domain_b.v1, period_b.1)
    });
    (seeds, overlap_points)
}

fn initial_subpatches(root: SubPatch, parent: &SurfaceDef, tolerance: Tolerance) -> Vec<SubPatch> {
    let mut layer = vec![root];
    for _ in 0..2 {
        let mut next = Vec::with_capacity(layer.len() * 2);
        for item in layer {
            if let Some((l, r)) = split_subpatch(&item, parent, tolerance) {
                next.push(l);
                next.push(r);
            } else {
                next.push(item);
            }
        }
        layer = next;
    }
    layer
}

#[allow(clippy::too_many_arguments)]
fn subdivide_pair(
    pa: &SubPatch,
    pb: &SubPatch,
    depth: usize,
    visits: &mut usize,
    surf_a: &SurfaceDef,
    domain_a: Domain,
    period_a: (Option<f64>, Option<f64>),
    surf_b: &SurfaceDef,
    domain_b: Domain,
    period_b: (Option<f64>, Option<f64>),
    tolerance: Tolerance,
    scale: f64,
    seeds: &mut Vec<Params>,
    overlap_points: &mut Vec<Point3>,
) {
    if !pa.bounds.intersects(&pb.bounds) || *visits >= MAX_SUBDIV_VISITS {
        return;
    }
    *visits += 1;

    let diag_a = pa.bounds.diagonal();
    let diag_b = pb.bounds.diagonal();
    let is_leaf = depth >= MAX_SUBDIV_DEPTH
        || (pa.flat && pb.flat && depth >= 2)
        || diag_a.max(diag_b) <= scale * 0.04;

    if is_leaf {
        let guesses = leaf_seed_guesses(surf_a, pa.domain, surf_b, pb.domain);
        for guess in guesses {
            if let Some(seed) = refine_nurbs_seed(
                surf_a, domain_a, period_a, surf_b, domain_b, period_b, guess, tolerance,
            ) {
                let sa =
                    eval_nurbs_folded(surf_a, domain_a, period_a, seed.get(U_A), seed.get(V_A));
                let sb =
                    eval_nurbs_folded(surf_b, domain_b, period_b, seed.get(U_B), seed.get(V_B));
                if let (Some(na), Some(nb)) = (sa.normal.normalized(), sb.normal.normalized())
                    && na.cross(nb).length() <= (tolerance.angular() * 4.0).max(1e-5)
                    && second_form_coincides(
                        surf_a,
                        (seed.get(U_A), seed.get(V_A)),
                        surf_b,
                        (seed.get(U_B), seed.get(V_B)),
                        na,
                    )
                {
                    overlap_points.push(sa.point);
                }
                seeds.push(seed);
            }
        }
        return;
    }

    if diag_a >= diag_b
        && let Some((a0, a1)) = split_subpatch(pa, surf_a, tolerance)
    {
        subdivide_pair(
            &a0,
            pb,
            depth + 1,
            visits,
            surf_a,
            domain_a,
            period_a,
            surf_b,
            domain_b,
            period_b,
            tolerance,
            scale,
            seeds,
            overlap_points,
        );
        subdivide_pair(
            &a1,
            pb,
            depth + 1,
            visits,
            surf_a,
            domain_a,
            period_a,
            surf_b,
            domain_b,
            period_b,
            tolerance,
            scale,
            seeds,
            overlap_points,
        );
        return;
    }
    if let Some((b0, b1)) = split_subpatch(pb, surf_b, tolerance) {
        subdivide_pair(
            pa,
            &b0,
            depth + 1,
            visits,
            surf_a,
            domain_a,
            period_a,
            surf_b,
            domain_b,
            period_b,
            tolerance,
            scale,
            seeds,
            overlap_points,
        );
        subdivide_pair(
            pa,
            &b1,
            depth + 1,
            visits,
            surf_a,
            domain_a,
            period_a,
            surf_b,
            domain_b,
            period_b,
            tolerance,
            scale,
            seeds,
            overlap_points,
        );
    } else if let Some(seed) = refine_nurbs_seed(
        surf_a,
        domain_a,
        period_a,
        surf_b,
        domain_b,
        period_b,
        center_of(pa.domain, pb.domain),
        tolerance,
    ) {
        seeds.push(seed);
    }
}

/// Generate candidate seed guesses for a leaf pair using bilinear triangle-pair crossings plus
/// the sub-patch midpoint fallback.
fn leaf_seed_guesses(
    surf_a: &SurfaceDef,
    da: Domain,
    surf_b: &SurfaceDef,
    db: Domain,
) -> Vec<Params> {
    let corners = |surf: &SurfaceDef, d: Domain| -> [(Point3, (f64, f64)); 4] {
        [
            (surf.eval(d.u0, d.v0).point, (d.u0, d.v0)),
            (surf.eval(d.u1, d.v0).point, (d.u1, d.v0)),
            (surf.eval(d.u1, d.v1).point, (d.u1, d.v1)),
            (surf.eval(d.u0, d.v1).point, (d.u0, d.v1)),
        ]
    };
    let ca = corners(surf_a, da);
    let cb = corners(surf_b, db);
    let tris_a = [[ca[0], ca[1], ca[2]], [ca[0], ca[2], ca[3]]];
    let tris_b = [[cb[0], cb[1], cb[2]], [cb[0], cb[2], cb[3]]];

    let mut guesses = Vec::new();
    for ta in &tris_a {
        for tb in &tris_b {
            if let Some(params) = tri_tri_seed(*ta, *tb) {
                guesses.push(params);
            }
        }
    }
    if guesses.is_empty() {
        guesses.push(center_of(da, db));
    }
    guesses
}

/// If two 3D triangles cross along a segment, return the midpoint of that segment mapped into
/// `(u_a, v_a, u_b, v_b)` via barycentric interpolation.
fn tri_tri_seed(ta: [(Point3, (f64, f64)); 3], tb: [(Point3, (f64, f64)); 3]) -> Option<Params> {
    let mut hits: Vec<([f64; 2], [f64; 2])> = Vec::new();
    for (i, j) in [(0, 1), (1, 2), (2, 0)] {
        if let Some((t_edge, (u_b, v_b))) = segment_triangle_hit(ta[i].0, ta[j].0, tb) {
            let ua = ta[i].1.0 + (ta[j].1.0 - ta[i].1.0) * t_edge;
            let va = ta[i].1.1 + (ta[j].1.1 - ta[i].1.1) * t_edge;
            hits.push(([ua, va], [u_b, v_b]));
        }
        if let Some((t_edge, (u_a, v_a))) = segment_triangle_hit(tb[i].0, tb[j].0, ta) {
            let ub = tb[i].1.0 + (tb[j].1.0 - tb[i].1.0) * t_edge;
            let vb = tb[i].1.1 + (tb[j].1.1 - tb[i].1.1) * t_edge;
            hits.push(([u_a, v_a], [ub, vb]));
        }
    }
    if hits.is_empty() {
        return None;
    }
    let inv = 1.0 / hits.len() as f64;
    let mut sum = [0.0; 4];
    for (a, b) in hits {
        sum[0] += a[0];
        sum[1] += a[1];
        sum[2] += b[0];
        sum[3] += b[1];
    }
    Some(Params([
        sum[0] * inv,
        sum[1] * inv,
        sum[2] * inv,
        sum[3] * inv,
    ]))
}

fn segment_triangle_hit(
    p0: Point3,
    p1: Point3,
    tri: [(Point3, (f64, f64)); 3],
) -> Option<(f64, (f64, f64))> {
    let d = p1 - p0;
    let e1 = tri[1].0 - tri[0].0;
    let e2 = tri[2].0 - tri[0].0;
    let h = d.cross(e2);
    let det = e1.dot(h);
    if !det.is_finite() || det.abs() <= 1e-15 {
        return None;
    }
    let inv_det = 1.0 / det;
    let s = p0 - tri[0].0;
    let b1 = s.dot(h) * inv_det;
    if !(-1e-9..=1.0 + 1e-9).contains(&b1) {
        return None;
    }
    let q = s.cross(e1);
    let b2 = d.dot(q) * inv_det;
    if b2 < -1e-9 || b1 + b2 > 1.0 + 1e-9 {
        return None;
    }
    let t = e2.dot(q) * inv_det;
    if !(-1e-9..=1.0 + 1e-9).contains(&t) {
        return None;
    }
    let b0 = (1.0 - b1 - b2).clamp(0.0, 1.0);
    let b1 = b1.clamp(0.0, 1.0);
    let b2 = b2.clamp(0.0, 1.0);
    let u = tri[0].1.0 * b0 + tri[1].1.0 * b1 + tri[2].1.0 * b2;
    let v = tri[0].1.1 * b0 + tri[1].1.1 * b1 + tri[2].1.1 * b2;
    Some((t.clamp(0.0, 1.0), (u, v)))
}

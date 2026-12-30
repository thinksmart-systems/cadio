use super::*;
use crate::face_split::{FaceSplitError, FaceSplitResult, SplitCurve};
use crate::ssi::{SsiOutcome, intersect_surfaces};
use crate::surface_eval::SurfaceEval;
use cadio_model::PCurve;

/// A blend ribbon along one edge or face-pair rail, ready for parting against adjacent faces.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(super) struct EdgeRibbon {
    pub edge: EntityId,
    pub faces: [EntityId; 2],
    pub surface: SurfaceDef,
    pub domain: Domain,
    pub sense: Sense,
    pub spine_ends: [Point3; 2],
}

/// Context for intersecting blend ribbons against adjacent support and end faces.
#[allow(dead_code)]
#[derive(Clone, Debug)]
pub(super) struct PartingContext {
    pub max_relimitation: usize,
}

impl Default for PartingContext {
    fn default() -> Self {
        Self {
            max_relimitation: 4,
        }
    }
}

impl PartingContext {
    /// Compute the parameter domain of `face` from its stated domain or boundary samples.
    pub(super) fn face_domain(body: &Body, face: &Face) -> Option<Domain> {
        if let Some(d) = face.domain {
            return Some(d);
        }
        let surface = body.surface(face.surface)?;
        let mut u0 = f64::INFINITY;
        let mut u1 = f64::NEG_INFINITY;
        let mut v0 = f64::INFINITY;
        let mut v1 = f64::NEG_INFINITY;
        let mut any = false;
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                for step in 0..=8 {
                    let t = step as f64 / 8.0;
                    let pt = curve.point_at(t);
                    if let Some(proj) = surface.closest_point(pt, None, body.tolerance.linear()) {
                        u0 = u0.min(proj.u);
                        u1 = u1.max(proj.u);
                        v0 = v0.min(proj.v);
                        v1 = v1.max(proj.v);
                        any = true;
                    }
                }
            }
        }
        if !any || !u0.is_finite() || !v0.is_finite() {
            return None;
        }
        let du = (u1 - u0).abs().max(1e-3) * 0.05;
        let dv = (v1 - v0).abs().max(1e-3) * 0.05;
        Some(Domain::new(u0 - du, u1 + du, v0 - dv, v1 + dv))
    }

    /// Intersect `ribbon` with `target_face` via `ssi::intersect_surfaces` to extract
    /// exact 3D + UV parting curves on both the ribbon (`pcurve_a`) and target face (`pcurve_b`).
    #[allow(dead_code)]
    pub(super) fn part_against_face(
        &self,
        body: &Body,
        ribbon: &EdgeRibbon,
        target_face_id: EntityId,
        tolerance: Tolerance,
    ) -> Result<Vec<SplitCurve>, KernelError> {
        let target_face = find_face(body, target_face_id).ok_or(KernelError::Degenerate {
            what: "parting target face does not exist in body",
        })?;
        let target_surface = body
            .surface(target_face.surface)
            .ok_or(KernelError::Degenerate {
                what: "parting target face states no surface",
            })?;
        let target_domain =
            Self::face_domain(body, target_face).ok_or(KernelError::Degenerate {
                what: "parting target face states no parameter domain",
            })?;
        let outcome = intersect_surfaces(
            &ribbon.surface,
            ribbon.domain,
            target_surface,
            target_domain,
            tolerance,
        )
        .map_err(|err| {
            refuse(format!(
                "parting intersection for Edge({}) against Face({}) failed: {err}",
                ribbon.edge.value(),
                target_face_id.value()
            ))
        })?;
        match outcome {
            SsiOutcome::Transverse { branches } => {
                Ok(branches.iter().map(SplitCurve::from_ssi_b).collect())
            }
            SsiOutcome::Disjoint
            | SsiOutcome::Coincident { .. }
            | SsiOutcome::TangentPoint { .. }
            | SsiOutcome::TangentCircle { .. }
            | SsiOutcome::TangentLine { .. } => Ok(Vec::new()),
        }
    }

    /// Project a 3D curve onto `surface` using `pcurve::curve_on` or `SurfaceEval::closest_point`.
    pub(super) fn project_curve_pcurve(
        surface: &SurfaceDef,
        domain: Option<Domain>,
        curve: &CurveDef,
        tolerance: Tolerance,
    ) -> Option<PCurve> {
        use crate::surface_eval::SurfaceEval;
        if let Some(pc) = crate::pcurve::curve_on(surface, curve) {
            return Some(pc);
        }
        let n = 128usize;
        let (mut pu, mut pv) = surface.period();
        let mut nurbs_u_range: Option<(f64, f64)> = None;
        let mut nurbs_v_range: Option<(f64, f64)> = None;
        if let SurfaceDef::Nurbs(nurbs) = surface {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            nurbs_u_range = Some((u0, u1));
            nurbs_v_range = Some((v0, v1));
            let vm = 0.5 * (v0 + v1);
            let um = 0.5 * (u0 + u1);
            if pu.is_none()
                && surface
                    .eval(u0, vm)
                    .point
                    .distance(surface.eval(u1, vm).point)
                    <= 1e-5
            {
                pu = Some(u1 - u0);
            }
            if pv.is_none()
                && surface
                    .eval(um, v0)
                    .point
                    .distance(surface.eval(um, v1).point)
                    <= 1e-5
            {
                pv = Some(v1 - v0);
            }
        }
        let mut pts_2d: Vec<Point2> = Vec::with_capacity(n + 1);
        for i in 0..=n {
            let t = i as f64 / n as f64;
            let p3 = curve.point_at(t);
            let proj = surface.closest_point(p3, domain, tolerance.linear() * 0.01)?;
            let mut u = proj.u;
            let mut v = proj.v;
            if let Some(&prev) = pts_2d.last() {
                if let Some(period_u) = pu {
                    while u - prev.x > 0.5 * period_u {
                        let cand = u - period_u;
                        if nurbs_u_range.is_some_and(|(u0, _)| cand < u0 - 1e-9) {
                            break;
                        }
                        u = cand;
                    }
                    while prev.x - u > 0.5 * period_u {
                        let cand = u + period_u;
                        if nurbs_u_range.is_some_and(|(_, u1)| cand > u1 + 1e-9) {
                            break;
                        }
                        u = cand;
                    }
                }
                if let Some(period_v) = pv {
                    while v - prev.y > 0.5 * period_v {
                        let cand = v - period_v;
                        if nurbs_v_range.is_some_and(|(v0, _)| cand < v0 - 1e-9) {
                            break;
                        }
                        v = cand;
                    }
                    while prev.y - v > 0.5 * period_v {
                        let cand = v + period_v;
                        if nurbs_v_range.is_some_and(|(_, v1)| cand > v1 + 1e-9) {
                            break;
                        }
                        v = cand;
                    }
                }
            }
            pts_2d.push(Point2::new(u, v));
        }
        if pts_2d.len() >= 2 && nurbs_u_range.is_none() && nurbs_v_range.is_none() {
            if let Some(period_u) = pu {
                let next_u = pts_2d[1].x;
                while pts_2d[0].x - next_u > 0.5 * period_u {
                    pts_2d[0].x -= period_u;
                }
                while next_u - pts_2d[0].x > 0.5 * period_u {
                    pts_2d[0].x += period_u;
                }
            }
            if let Some(period_v) = pv {
                let next_v = pts_2d[1].y;
                while pts_2d[0].y - next_v > 0.5 * period_v {
                    pts_2d[0].y -= period_v;
                }
                while next_v - pts_2d[0].y > 0.5 * period_v {
                    pts_2d[0].y += period_v;
                }
            }
        }
        let spans = 96usize;
        let n_u = spans + 3;
        let eval_uv = |t: f64| -> Point3 {
            let s = (t.clamp(0.0, 1.0) * n as f64).min(n as f64);
            let idx = (s.floor() as usize).min(n - 1);
            let frac = s - idx as f64;
            let x = pts_2d[idx].x + (pts_2d[idx + 1].x - pts_2d[idx].x) * frac;
            let y = pts_2d[idx].y + (pts_2d[idx + 1].y - pts_2d[idx].y) * frac;
            Point3::new(x, y, 0.0)
        };
        let ctrl_3d = fit_uniform_cubic(eval_uv, spans).ok()?;
        let mut ctrl_2d: Vec<Point2> = ctrl_3d.into_iter().map(|p| Point2::new(p.x, p.y)).collect();
        if let (Some(&p0), Some(&pn)) = (pts_2d.first(), pts_2d.last()) {
            let snap = |mut p: Point2| -> Point2 {
                if let Some(d) = domain {
                    let tol_uv = 1e-4;
                    if (p.x - d.u0).abs() <= tol_uv {
                        p.x = d.u0;
                    } else if (p.x - d.u1).abs() <= tol_uv {
                        p.x = d.u1;
                    }
                    if (p.y - d.v0).abs() <= tol_uv {
                        p.y = d.v0;
                    } else if (p.y - d.v1).abs() <= tol_uv {
                        p.y = d.v1;
                    }
                }
                p
            };
            ctrl_2d[0] = snap(p0);
            ctrl_2d[n_u - 1] = snap(pn);
        }
        let mut knots = Vec::with_capacity(n_u + 4);
        knots.extend(std::iter::repeat_n(0.0, 4));
        for i in 1..spans {
            knots.push(i as f64 / spans as f64);
        }
        knots.extend(std::iter::repeat_n(1.0, 4));
        let nurbs2 = cadio_model::NurbsCurve2::new(3, ctrl_2d, vec![1.0; n_u], knots).ok()?;
        Some(PCurve::Nurbs2(nurbs2))
    }

    /// Relimit `face_id` along `splits` using `face_split::split_face`, preserving untouched
    /// internal hole loops verbatim.
    pub(super) fn relimit_face(
        &self,
        body: &Body,
        face_id: EntityId,
        splits: &[SplitCurve],
        tolerance: Tolerance,
    ) -> Result<FaceSplitResult, FaceSplitError> {
        imported_fillet::relimit_face_preserving_holes(body, face_id, splits, tolerance)
    }
}

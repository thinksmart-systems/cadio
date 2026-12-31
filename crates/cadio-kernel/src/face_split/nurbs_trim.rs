//! General 2D UV arrangement trimming for `SurfaceDef::Nurbs` faces.
//!
//! Handles boundary-to-boundary cuts, multi-branch spline crossings, closed internal hole loops
//! (`Loop::internal = true`), and periodic NURBS UV unwrapping (`SurfaceEval::period().is_some()`),
//! emitting synchronized `CurveDef::Nurbs` + `PCurve::Nurbs2` edges verified with `pcurve::agrees`.

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    NurbsCurve, NurbsCurve2, NurbsSurface, PCurve, Point2, Point3, Sense, Shell, SurfaceDef,
    SurfaceRef, Tolerance, Vertex,
};

use super::cycles::{
    Outline, cycle_polygon, cycle_representative, inside_polygon, point_in_region, region_area,
    region_polygons, signed_area,
};
use super::imprint::{nearest_parameter, same_chord, samples};
use super::{
    Arc, Chart, CycleGeometry, FaceSplitError, FaceSplitResult, NODE_MERGE, Nodes, Source,
    SplitCurve, chart_extent, shift_u, shift_v, sub_curve, sub_pcurve, window,
};
use crate::nurbs_ops;
use crate::pcurve;
use crate::spatial::{Aabb3, Bvh, orient2d};
use crate::surface_eval::SurfaceEval;

/// Split a `SurfaceDef::Nurbs` face along `splits` in its 2D `(u, v)` parameter plane.
pub(super) fn split_nurbs_face(
    body: &Body,
    face_id: EntityId,
    face: &Face,
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    splits: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<FaceSplitResult, FaceSplitError> {
    if patch.validate().is_err() {
        return Err(FaceSplitError::DegenerateSplit(
            "invalid NURBS surface control net",
        ));
    }

    let ([pu0, pu1], [pv0, pv1]) = patch.domain();
    let patch_domain = Domain::new(pu0, pu1, pv0, pv1);
    let mut chart = nurbs_chart(
        surface,
        patch,
        tolerance,
        face.domain.unwrap_or(patch_domain),
    );

    let (mut boundary, mut loops) =
        nurbs_boundary_sources(body, face, surface, patch, &chart, tolerance)?;

    let stated = face
        .domain
        .filter(|d| d.u1 > d.u0 && d.v1 > d.v0)
        .map(|d| (d.u0, d.u1, d.v0, d.v1))
        .unwrap_or((pu0, pu1, pv0, pv1));
    chart.window = stated;

    // Open a periodic NURBS band (two winding rims along u) using an exact isoparametric spline
    // meridian rather than a straight 3D chord.
    let (seam_u, seam_v) = if open_periodic_nurbs_band(
        face,
        surface,
        patch,
        splits,
        &mut boundary,
        &mut loops,
        &mut chart,
        tolerance,
    ) {
        (true, false)
    } else {
        window::place_boundary(face, &mut boundary, &chart)
    };

    let mut region = region_polygons(&boundary, &loops, &chart);
    let mut chart_area = region_area(&region);
    if chart_area.abs() <= chart.area_epsilon() {
        let (u0, u1, v0, v1) = stated;
        region = vec![vec![
            Point2::new(u0, v0),
            Point2::new(u1, v0),
            Point2::new(u1, v1),
            Point2::new(u0, v1),
        ]];
        chart_area = region_area(&region);
    }
    if chart_area.abs() <= chart.area_epsilon() {
        return Err(FaceSplitError::MissingDomain { face: face_id });
    }
    let turned = chart_area < 0.0;

    if seam_u {
        chart.period.0 = None;
    }
    if seam_v {
        chart.period.1 = None;
    }
    let mut cuts = nurbs_cut_sources(splits, surface, patch, face, &chart, tolerance)?;

    imprint_nurbs_curves(&mut cuts, &mut boundary, &chart);

    let mut nodes = Nodes::default();
    let mut arcs = Vec::new();
    for source in boundary.iter().chain(cuts.iter()) {
        append_nurbs_arcs(source, &chart, &mut nodes, &mut arcs)?;
    }

    // Trace minimal cycles with analytical spline tangent and curvature ordering.
    let cycles = trace_nurbs_cycles(&arcs, nodes.points.len());
    let polygons: Vec<Vec<Point2>> = cycles
        .iter()
        .map(|cycle| cycle_polygon(cycle, &arcs, &chart))
        .collect();
    let outlines: Vec<Outline> = polygons
        .iter()
        .map(|polygon| Outline::of(polygon.clone()))
        .collect();
    let geometry: Vec<CycleGeometry> = cycles
        .iter()
        .enumerate()
        .map(|(cycle_index, cycle)| {
            let polygon = polygons[cycle_index].clone();
            let area = signed_area(&polygon);
            let representative = cycle_representative(cycle_index, cycle, &outlines, area, &arcs);
            CycleGeometry {
                area,
                representative,
                polygon,
                inside: point_in_region(representative, &region, &chart),
            }
        })
        .collect();

    let epsilon = chart.area_epsilon();
    let faces: Vec<usize> = (0..cycles.len())
        .filter(|&i| geometry[i].area > epsilon && geometry[i].inside)
        .collect();
    let holes: Vec<usize> = (0..cycles.len())
        .filter(|&i| geometry[i].area < -epsilon && geometry[i].inside)
        .collect();
    if faces.len() < 2 {
        return Err(FaceSplitError::NoOpSplit);
    }

    // Assign each CW hole loop to the smallest containing CCW outer face (`Loop::internal = true`).
    let mut assigned: Vec<Vec<usize>> = vec![Vec::new(); faces.len()];
    for hole in holes {
        let point = geometry[hole].representative;
        let mut parent: Option<(f64, usize)> = None;
        for (slot, cycle) in faces.iter().enumerate() {
            if !inside_polygon(point, &geometry[*cycle].polygon, &chart) {
                continue;
            }
            let area = geometry[*cycle].area;
            if parent.is_none_or(|(best, _)| area < best) {
                parent = Some((area, slot));
            }
        }
        if let Some((_, slot)) = parent {
            assigned[slot].push(hole);
        }
    }

    assemble_nurbs_sheet(
        face, surface, &cycles, &faces, &assigned, &arcs, &nodes, turned, face_id, tolerance,
    )
}

// ---------------------------------------------------------------------------------------------
// Chart metrics & periodic NURBS boundary preparation
// ---------------------------------------------------------------------------------------------

fn nurbs_chart(
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    tolerance: Tolerance,
    domain: Domain,
) -> Chart {
    let (mut along_u, mut along_v) = (0.0_f64, 0.0_f64);
    const STEPS: usize = 6;
    for i in 0..=STEPS {
        let u = domain.u0 + (domain.u1 - domain.u0) * (i as f64 / STEPS as f64);
        for j in 0..=STEPS {
            let v = domain.v0 + (domain.v1 - domain.v0) * (j as f64 / STEPS as f64);
            let s = surface.eval(u, v);
            along_u = along_u.max(s.du.length());
            along_v = along_v.max(s.dv.length());
        }
    }
    let metric = |v: f64| if v.is_finite() && v > 0.0 { v } else { 1.0 };
    let (mut period_u, mut period_v) = surface.period();
    let ([pu0, pu1], [pv0, pv1]) = patch.domain();
    let admit = (tolerance.linear() * 10.0).max(1e-9);
    if period_u.is_none()
        && pu1 > pu0
        && (0..=4).all(|k| {
            let v = pv0 + (pv1 - pv0) * (k as f64 / 4.0);
            crate::nurbs::evaluate(patch, pu0, v)
                .0
                .distance(crate::nurbs::evaluate(patch, pu1, v).0)
                <= admit
        })
    {
        period_u = Some(pu1 - pu0);
    }
    if period_v.is_none()
        && pv1 > pv0
        && (0..=4).all(|k| {
            let u = pu0 + (pu1 - pu0) * (k as f64 / 4.0);
            crate::nurbs::evaluate(patch, u, pv0)
                .0
                .distance(crate::nurbs::evaluate(patch, u, pv1).0)
                <= admit
        })
    {
        period_v = Some(pv1 - pv0);
    }
    Chart {
        period: (period_u, period_v),
        u_tol: tolerance.linear() / metric(along_u),
        v_tol: tolerance.linear() / metric(along_v),
        window: (domain.u0, domain.u1, domain.v0, domain.v1),
    }
}

fn nurbs_boundary_sources(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    chart: &Chart,
    tolerance: Tolerance,
) -> Result<(Vec<Source>, Vec<Vec<usize>>), FaceSplitError> {
    let mut sources: Vec<Source> = Vec::new();
    let mut loops: Vec<Vec<usize>> = Vec::new();
    let admit = (tolerance.linear() * 10.0).max(face.tolerance.linear() * 4.0);

    for loop_ in &face.loops {
        let mut members = Vec::new();
        let mut previous: Option<Point2> = None;
        for coedge in &loop_.coedges {
            let edge = body
                .edge(coedge.edge)
                .ok_or(FaceSplitError::Topology("a coedge that names no edge"))?;
            let curve = body
                .curve(edge.curve)
                .ok_or(FaceSplitError::Topology("an edge that names no curve"))?
                .clone();
            let edge_admit = admit.max(edge.tolerance.linear() * 4.0);
            let mut pcurve = match &coedge.pcurve {
                Some(pc) if pcurve::agrees(surface, &curve, pc, edge_admit) => pc.clone(),
                _ => pcurve::for_coedge(body, face.surface, coedge.edge)
                    .filter(|pc| pcurve::agrees(surface, &curve, pc, edge_admit))
                    .or_else(|| {
                        invert_nurbs_boundary_pcurve(surface, patch, &curve, chart, tolerance)
                    })
                    .or_else(|| coedge.pcurve.clone())
                    .ok_or(FaceSplitError::MissingPCurve { edge: coedge.edge })?,
            };
            let forward = coedge.sense == Sense::Forward;
            if let Some(last) = previous {
                let at = if forward {
                    pcurve.point_at(0.0)
                } else {
                    pcurve.point_at(1.0)
                };
                if let Some(period) = chart.period.0 {
                    let turn = ((last.x - at.x) / period).round();
                    if turn != 0.0 {
                        pcurve = shift_u(&pcurve, turn * period);
                    }
                }
                if let Some(period) = chart.period.1 {
                    let turn = ((last.y - at.y) / period).round();
                    if turn != 0.0 {
                        pcurve = shift_v(&pcurve, turn * period);
                    }
                }
            }
            let leaving = if forward {
                pcurve.point_at(1.0)
            } else {
                pcurve.point_at(0.0)
            };
            previous = Some(leaving);
            let closed = curve.is_closed()
                || (curve.point_at(0.0).distance(curve.point_at(1.0)) <= tolerance.linear() * 4.0
                    && chart.apart(pcurve.point_at(0.0), pcurve.point_at(1.0)) <= NODE_MERGE);
            members.push(sources.len());
            sources.push(Source {
                curve,
                pcurve,
                closed,
                forward,
                tolerance: Some(edge.tolerance),
                end_tolerances: [None, None],
                params: Vec::new(),
            });
        }
        if members.is_empty() {
            return Err(FaceSplitError::MissingDomain { face: face.id });
        }
        loops.push(members);
    }
    Ok((sources, loops))
}

/// Invert a 3D boundary curve onto `patch` using warm-started Newton inversion, preferring an exact
/// `PCurve::Line2` when collinear in UV and falling back to a smooth degree-1 sampled `PCurve::Nurbs2`.
fn invert_nurbs_boundary_pcurve(
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    curve: &CurveDef,
    chart: &Chart,
    tolerance: Tolerance,
) -> Option<PCurve> {
    const STEPS: usize = 48;
    let ([u0, u1], [v0, v1]) = patch.domain();
    let domain = Domain::new(u0, u1, v0, v1);
    let invert_tol = (tolerance.linear() * 0.1).max(1e-12);
    let admit_tol = (tolerance.linear() * 100.0).max(1e-6);

    let mut pts: Vec<Point2> = Vec::with_capacity(STEPS + 1);
    let mut prev: Option<(f64, f64)> = None;
    for step in 0..=STEPS {
        let t = step as f64 / STEPS as f64;
        let p3 = curve.point_at(t);
        let (mut u, mut v) = prev
            .and_then(|seed| warm_invert_nurbs(patch, p3, seed, admit_tol))
            .or_else(|| surface.invert(p3, Some(domain), invert_tol))
            .or_else(|| {
                surface
                    .closest_point(p3, Some(domain), invert_tol)
                    .filter(|proj| proj.distance <= admit_tol)
                    .map(|proj| (proj.u, proj.v))
            })?;
        if surface.eval(u, v).point.distance(p3) > admit_tol {
            return None;
        }
        if let Some((lu, lv)) = prev {
            u = chart.continued(chart.period.0, u, lu);
            v = chart.continued(chart.period.1, v, lv);
        }
        prev = Some((u, v));
        pts.push(Point2::new(u, v));
    }

    let first = pts[0];
    let last = pts[STEPS];
    let line_candidate = PCurve::Line2 {
        from: first,
        to: last,
    };
    if pcurve::agrees(surface, curve, &line_candidate, tolerance.linear()) {
        return Some(line_candidate);
    }

    let uv_fit_tol = (0.25 * chart.u_tol.min(chart.v_tol)).clamp(1e-11, 1e-5);
    let eval_uv = |t: f64| -> Point3 {
        let scaled = t.clamp(0.0, 1.0) * STEPS as f64;
        let idx = (scaled.floor() as usize).min(STEPS - 1);
        let frac = scaled - idx as f64;
        let seed_u = pts[idx].x + (pts[idx + 1].x - pts[idx].x) * frac;
        let seed_v = pts[idx].y + (pts[idx + 1].y - pts[idx].y) * frac;
        let wrap = |val: f64, lo: f64, period: Option<f64>| match period {
            Some(p) if p > 0.0 => lo + (val - lo).rem_euclid(p),
            _ => val,
        };
        let p3 = curve.point_at(t.clamp(0.0, 1.0));
        let seed = (
            wrap(seed_u, u0, chart.period.0),
            wrap(seed_v, v0, chart.period.1),
        );
        let Some((mut u, mut v)) = warm_invert_nurbs(patch, p3, seed, admit_tol)
            .or_else(|| surface.invert(p3, Some(domain), invert_tol))
        else {
            return Point3::new(f64::NAN, f64::NAN, 0.0);
        };
        u = chart.continued(chart.period.0, u, seed_u);
        v = chart.continued(chart.period.1, v, seed_v);
        Point3::new(u, v, 0.0)
    };
    if let Ok(fitted) = nurbs_ops::fit_cubic_curve(eval_uv, uv_fit_tol, 256)
        && let Ok(nurbs2) = NurbsCurve2::new(
            fitted.degree,
            fitted
                .control
                .into_iter()
                .map(|p| Point2::new(p.x, p.y))
                .collect(),
            fitted.weights,
            fitted.knots,
        )
    {
        let candidate = PCurve::Nurbs2(nurbs2);
        if worst_sync_error(surface, curve, &candidate) <= tolerance.linear().max(1e-9) * 8.0 {
            return Some(candidate);
        }
    }

    let mut knots = vec![0.0, 0.0];
    for step in 1..STEPS {
        knots.push(step as f64 / STEPS as f64);
    }
    knots.extend([1.0, 1.0]);
    NurbsCurve2::new(1, pts, vec![1.0; STEPS + 1], knots)
        .ok()
        .map(PCurve::Nurbs2)
}

fn warm_invert_nurbs(
    patch: &NurbsSurface,
    target: Point3,
    seed: (f64, f64),
    admit: f64,
) -> Option<(f64, f64)> {
    let ([u0, u1], [v0, v1]) = patch.domain();
    let (mut u, mut v) = (seed.0.clamp(u0, u1), seed.1.clamp(v0, v1));
    let target_v = cadio_model::Vector3::from(target);
    for _ in 0..16 {
        let (pt, du, dv) = crate::nurbs::evaluate(patch, u, v);
        let res = cadio_model::Vector3::from(pt) - target_v;
        if res.length() <= admit * 1e-3 {
            return Some((u, v));
        }
        let a = du.dot(du);
        let b = du.dot(dv);
        let c = dv.dot(dv);
        let det = a * c - b * b;
        if !det.is_finite() || det.abs() <= 1e-18 {
            break;
        }
        let p = -du.dot(res);
        let q = -dv.dot(res);
        let step_u = (p * c - q * b) / det;
        let step_v = (a * q - b * p) / det;
        if !step_u.is_finite() || !step_v.is_finite() {
            break;
        }
        let nu = (u + step_u).clamp(u0, u1);
        let nv = (v + step_v).clamp(v0, v1);
        let moved = (nu - u).abs().max((nv - v).abs());
        u = nu;
        v = nv;
        if moved <= 1e-14 {
            break;
        }
    }
    let (pt, _, _) = crate::nurbs::evaluate(patch, u, v);
    (pt.distance(target) <= admit).then_some((u, v))
}

/// Open a singly-periodic NURBS band (two winding rims along `u`) with an exact isoparametric
/// cubic NURBS meridian along `u = u_seam`, keeping internal holes intact inside the window.
#[allow(clippy::too_many_arguments)]
fn open_periodic_nurbs_band(
    face: &Face,
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    splits: &[SplitCurve],
    boundary: &mut Vec<Source>,
    loops: &mut Vec<Vec<usize>>,
    chart: &mut Chart,
    tolerance: Tolerance,
) -> bool {
    let Some(period) = chart.period.0 else {
        return false;
    };
    if chart.period.1.is_some() || loops.len() != face.loops.len() {
        return false;
    }
    let u_eps = (chart.u_tol * 10.0).max(1e-4);
    let mut winding_loops: Vec<(usize, f64)> = Vec::new();
    let mut hole_loops: Vec<usize> = Vec::new();
    for (idx, members) in loops.iter().enumerate() {
        let Some(&first_i) = members.first() else {
            return false;
        };
        let Some(&last_i) = members.last() else {
            return false;
        };
        let p_first = if boundary[first_i].forward {
            boundary[first_i].pcurve.point_at(0.0)
        } else {
            boundary[first_i].pcurve.point_at(1.0)
        };
        let p_last = if boundary[last_i].forward {
            boundary[last_i].pcurve.point_at(1.0)
        } else {
            boundary[last_i].pcurve.point_at(0.0)
        };
        let du = p_last.x - p_first.x;
        if face.loops[idx].internal {
            if du.abs() > u_eps {
                return false;
            }
            hole_loops.push(idx);
        } else if (du.abs() - period).abs() <= u_eps {
            winding_loops.push((idx, du));
        } else {
            return false;
        }
    }
    if winding_loops.len() != 2 {
        return false;
    }

    // Try standard `open_band` first (fast when meridian is straight, e.g. rational cylinder).
    if window::open_band(face, surface, splits, boundary, loops, chart, tolerance).is_some() {
        return true;
    }

    // For a curved periodic NURBS band (whose meridian is curved rather than a straight line),
    // open along the canonical patch seam `u0` if both rims start/end at `u0` and `u0 + period`.
    let ([pu0, pu1], _) = patch.domain();
    let (rim0_idx, du0) = winding_loops[0];
    let (rim1_idx, du1) = winding_loops[1];
    let ends_of = |members: &[usize]| -> Option<(Point2, Point2)> {
        let a = &boundary[*members.first()?];
        let b = &boundary[*members.last()?];
        let p0 = if a.forward {
            a.pcurve.point_at(0.0)
        } else {
            a.pcurve.point_at(1.0)
        };
        let p1 = if b.forward {
            b.pcurve.point_at(1.0)
        } else {
            b.pcurve.point_at(0.0)
        };
        Some((p0, p1))
    };
    let (Some((r0_s, r0_e)), Some((r1_s, r1_e))) =
        (ends_of(&loops[rim0_idx]), ends_of(&loops[rim1_idx]))
    else {
        return false;
    };
    let at_u0 = |x: f64| (x - pu0).abs() <= u_eps || (x - pu1).abs() <= u_eps;
    if !(at_u0(r0_s.x) && at_u0(r0_e.x) && at_u0(r1_s.x) && at_u0(r1_e.x)) {
        return false;
    }

    let v0 = 0.5 * (r0_s.y + r0_e.y);
    let v1 = 0.5 * (r1_s.y + r1_e.y);
    if (v1 - v0).abs() <= chart.v_tol * 10.0 {
        return false;
    }
    let Ok(mer_curve) = nurbs_ops::fit_cubic_curve(
        |t| surface.eval(pu0, v0 + (v1 - v0) * t).point,
        (tolerance.linear() * 0.1).max(1e-12),
        128,
    ) else {
        return false;
    };
    let mer_def = CurveDef::Nurbs(mer_curve);
    let make_mer = |u: f64, forward: bool| {
        let pcurve = PCurve::Line2 {
            from: Point2::new(u, v0),
            to: Point2::new(u, v1),
        };
        pcurve::agrees(surface, &mer_def, &pcurve, tolerance.linear()).then(|| Source {
            curve: mer_def.clone(),
            pcurve,
            closed: false,
            forward,
            tolerance: None,
            end_tolerances: [None, None],
            params: Vec::new(),
        })
    };

    let rim0_pos = du0 > 0.0;
    let rim1_pos = du1 > 0.0;
    let (first_u, second_u) = if rim0_pos { (pu1, pu0) } else { (pu0, pu1) };
    let (Some(mer_first), Some(mer_second)) = (make_mer(first_u, true), make_mer(second_u, false))
    else {
        return false;
    };

    let mut new_boundary = Vec::new();
    let mut outer_loop = Vec::new();
    for &idx in &loops[rim0_idx] {
        outer_loop.push(new_boundary.len());
        new_boundary.push(clone_source(&boundary[idx]));
    }
    outer_loop.push(new_boundary.len());
    new_boundary.push(mer_first);

    let mut chain1: Vec<Source> = loops[rim1_idx]
        .iter()
        .map(|&idx| clone_source(&boundary[idx]))
        .collect();
    if rim0_pos == rim1_pos {
        chain1.reverse();
        for src in &mut chain1 {
            src.forward = !src.forward;
        }
    }
    for src in chain1 {
        outer_loop.push(new_boundary.len());
        new_boundary.push(src);
    }
    outer_loop.push(new_boundary.len());
    new_boundary.push(mer_second);

    let mut new_loops = vec![outer_loop];
    for hole_idx in hole_loops {
        let mut ring = Vec::new();
        for &idx in &loops[hole_idx] {
            ring.push(new_boundary.len());
            new_boundary.push(clone_source(&boundary[idx]));
        }
        new_loops.push(ring);
    }

    *boundary = new_boundary;
    *loops = new_loops;
    chart.window.0 = pu0;
    chart.window.1 = pu1;
    if let Some((_, _, v_lo, v_hi)) = chart_extent(boundary, chart) {
        chart.window.2 = chart.window.2.min(v_lo);
        chart.window.3 = chart.window.3.max(v_hi);
    }
    true
}

fn clone_source(src: &Source) -> Source {
    Source {
        curve: src.curve.clone(),
        pcurve: src.pcurve.clone(),
        closed: src.closed,
        forward: src.forward,
        tolerance: src.tolerance,
        end_tolerances: src.end_tolerances,
        params: Vec::new(),
    }
}

fn clamp_pcurve_to_domain(pcurve: &PCurve, u_dom: [f64; 2], v_dom: [f64; 2]) -> PCurve {
    let clamp =
        |p: Point2| Point2::new(p.x.clamp(u_dom[0], u_dom[1]), p.y.clamp(v_dom[0], v_dom[1]));
    match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: clamp(*from),
            to: clamp(*to),
        },
        PCurve::Nurbs2(spline) => PCurve::Nurbs2(NurbsCurve2 {
            degree: spline.degree,
            control: spline.control.iter().map(|&p| clamp(p)).collect(),
            weights: spline.weights.clone(),
            knots: spline.knots.clone(),
        }),
        other => other.clone(),
    }
}

fn nurbs_cut_sources(
    splits: &[SplitCurve],
    surface: &SurfaceDef,
    patch: &NurbsSurface,
    face: &Face,
    chart: &Chart,
    tolerance: Tolerance,
) -> Result<Vec<Source>, FaceSplitError> {
    let agree_tol = tolerance.linear().max(face.tolerance.linear());
    let (u_dom, v_dom) = patch.domain();
    let clamped_splits: Vec<SplitCurve> = splits
        .iter()
        .map(|s| {
            let pc = clamp_pcurve_to_domain(&s.pcurve, u_dom, v_dom);
            if pcurve::agrees(surface, &s.curve_3d, &pc, agree_tol) {
                SplitCurve::new(s.curve_3d.clone(), pc, s.closed)
            } else {
                s.clone()
            }
        })
        .collect();
    let base = window::cut_sources(
        &clamped_splits,
        surface,
        chart,
        tolerance.with_linear(agree_tol).unwrap_or(tolerance),
    )?;
    let mut out = Vec::with_capacity(base.len());
    for mut src in base {
        let ends_close_3d =
            src.curve.point_at(0.0).distance(src.curve.point_at(1.0)) <= agree_tol * 10.0;
        src.closed = ends_close_3d;
        out.push(src);
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Exact 2D UV spline imprinting (with analytical NurbsCurve2 derivatives)
// ---------------------------------------------------------------------------------------------

fn pcurve_derivative(curve: &PCurve, t: f64) -> (f64, f64) {
    match curve {
        PCurve::Line2 { from, to } => (to.x - from.x, to.y - from.y),
        PCurve::Circle2 {
            radius,
            start,
            span,
            ..
        } => {
            let a = start + span * t;
            (-radius * span * a.sin(), radius * span * a.cos())
        }
        PCurve::Ellipse2 {
            x_axis,
            major,
            minor,
            start,
            span,
            ..
        } => {
            let a = start + span * t;
            let (sa, ca) = a.sin_cos();
            let y_axis = cadio_model::Vector2::new(-x_axis.y, x_axis.x);
            let sx = -major * span * sa;
            let sy = minor * span * ca;
            (x_axis.x * sx + y_axis.x * sy, x_axis.y * sx + y_axis.y * sy)
        }
        PCurve::Nurbs2(spline) => {
            let lifted = NurbsCurve {
                degree: spline.degree,
                control: spline
                    .control
                    .iter()
                    .map(|p| Point3::new(p.x, p.y, 0.0))
                    .collect(),
                weights: spline.weights.clone(),
                knots: spline.knots.clone(),
            };
            let [lo, hi] = lifted.domain();
            let span = hi - lo;
            let d = nurbs_ops::evaluate_curve_d2(&lifted, lo + span * t.clamp(0.0, 1.0));
            (d.d1.x * span, d.d1.y * span)
        }
    }
}

fn pcurve_d2(curve: &PCurve, t: f64) -> ((f64, f64), (f64, f64)) {
    match curve {
        PCurve::Nurbs2(spline) => {
            let lifted = NurbsCurve {
                degree: spline.degree,
                control: spline
                    .control
                    .iter()
                    .map(|p| Point3::new(p.x, p.y, 0.0))
                    .collect(),
                weights: spline.weights.clone(),
                knots: spline.knots.clone(),
            };
            let [lo, hi] = lifted.domain();
            let span = hi - lo;
            let d = nurbs_ops::evaluate_curve_d2(&lifted, lo + span * t.clamp(0.0, 1.0));
            (
                (d.d1.x * span, d.d1.y * span),
                (d.d2.x * span * span, d.d2.y * span * span),
            )
        }
        _ => {
            let d1 = pcurve_derivative(curve, t);
            let h = 1e-5;
            let t0 = (t - h).max(0.0);
            let t1 = (t + h).min(1.0);
            let span = (t1 - t0).max(1e-12);
            let a = pcurve_derivative(curve, t0);
            let b = pcurve_derivative(curve, t1);
            (d1, ((b.0 - a.0) / span, (b.1 - a.1) / span))
        }
    }
}

fn imprint_nurbs_curves(cuts: &mut [Source], boundary: &mut [Source], chart: &Chart) {
    let mut hits: Vec<(bool, usize, f64)> = Vec::new();
    for (ci, cut) in cuts.iter().enumerate() {
        for (ri, rim) in boundary.iter().enumerate() {
            for (t_cut, t_rim) in uv_intersections(&cut.pcurve, &rim.pcurve, chart) {
                hits.push((true, ci, t_cut));
                hits.push((false, ri, t_rim));
            }
        }
    }
    for i in 0..cuts.len() {
        for j in i + 1..cuts.len() {
            for (ti, tj) in uv_intersections(&cuts[i].pcurve, &cuts[j].pcurve, chart) {
                hits.push((true, i, ti));
                hits.push((true, j, tj));
            }
        }
    }

    // Endpoint-to-curve incidences (cut ends on boundary, boundary ends on cut, cut ends on cut).
    for (ci, cut) in cuts.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = cut.pcurve.point_at(end);
            for (ri, rim) in boundary.iter().enumerate() {
                if let Some(t) = nearest_parameter(&rim.pcurve, at, chart)
                    && chart.apart(rim.pcurve.point_at(t), at) <= NODE_MERGE
                {
                    hits.push((true, ci, end));
                    hits.push((false, ri, t));
                }
            }
        }
    }
    for (ri, rim) in boundary.iter().enumerate() {
        for end in [0.0, 1.0] {
            let at = rim.pcurve.point_at(end);
            for (ci, cut) in cuts.iter().enumerate() {
                if let Some(t) = nearest_parameter(&cut.pcurve, at, chart)
                    && chart.apart(cut.pcurve.point_at(t), at) <= NODE_MERGE
                {
                    hits.push((true, ci, t));
                    hits.push((false, ri, end));
                }
            }
        }
    }
    for i in 0..cuts.len() {
        for j in 0..cuts.len() {
            if i == j {
                continue;
            }
            for end in [0.0, 1.0] {
                let at = cuts[i].pcurve.point_at(end);
                if let Some(t) = nearest_parameter(&cuts[j].pcurve, at, chart)
                    && chart.apart(cuts[j].pcurve.point_at(t), at) <= NODE_MERGE
                {
                    hits.push((true, i, end));
                    hits.push((true, j, t));
                }
            }
        }
    }

    for (is_cut, idx, param) in hits {
        if !(param.is_finite() && (-1e-9..=1.0 + 1e-9).contains(&param)) {
            continue;
        }
        let param = param.clamp(0.0, 1.0);
        if is_cut {
            cuts[idx].params.push(param);
        } else {
            boundary[idx].params.push(param);
        }
    }
}

fn uv_intersections(one: &PCurve, other: &PCurve, chart: &Chart) -> Vec<(f64, f64)> {
    let left = samples(one, chart);
    let right = samples(other, chart);
    if left.len() < 2 || right.len() < 2 {
        return Vec::new();
    }
    let pad_u = (chart.u_tol * NODE_MERGE).max(1e-9);
    let pad_v = (chart.v_tol * NODE_MERGE).max(1e-9);
    let box_of = |a: Point2, b: Point2| {
        Aabb3::new(
            Point3::new(a.x.min(b.x) - pad_u, a.y.min(b.y) - pad_v, 0.0),
            Point3::new(a.x.max(b.x) + pad_u, a.y.max(b.y) + pad_v, 0.0),
        )
    };
    let left_boxes: Vec<(usize, Aabb3)> = (0..left.len() - 1)
        .map(|i| (i, box_of(left[i].1, left[i + 1].1)))
        .collect();
    let right_boxes: Vec<(usize, Aabb3)> = (0..right.len() - 1)
        .map(|i| (i, box_of(right[i].1, right[i + 1].1)))
        .collect();
    let pairs = Bvh::build(&left_boxes).overlap_pairs(&Bvh::build(&right_boxes));
    let mut found: Vec<(f64, f64)> = Vec::new();
    for (i, j) in pairs {
        let (t0, p) = left[i];
        let (t1, q) = left[i + 1];
        let (s0, r) = right[j];
        let (s1, s) = right[j + 1];
        if !uv_segments_touch(p, q, r, s, chart) {
            continue;
        }
        let seed = uv_segment_seed(p, q, r, s)
            .map(|(a, b)| (t0 + (t1 - t0) * a, s0 + (s1 - s0) * b))
            .unwrap_or((0.5 * (t0 + t1), 0.5 * (s0 + s1)));
        if let Some(hit) = refine_uv_hit(one, other, seed, chart)
            && (is_uv_crossing(one, other, hit.0, chart)
                || is_uv_crossing(other, one, hit.1, chart))
        {
            found.push(hit);
        }
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    found.dedup_by(|a, b| (a.0 - b.0).abs() <= 1e-8 && (a.1 - b.1).abs() <= 1e-8);
    found
}

fn uv_segments_touch(p: Point2, q: Point2, r: Point2, s: Point2, chart: &Chart) -> bool {
    let o1 = orient2d(r, s, p);
    let o2 = orient2d(r, s, q);
    let o3 = orient2d(p, q, r);
    let o4 = orient2d(p, q, s);
    if ![o1, o2, o3, o4].iter().all(|v| v.is_finite()) {
        return false;
    }
    if o1 * o2 <= 0.0 && o3 * o4 <= 0.0 {
        return true;
    }
    let nearest = |pt: Point2, a: Point2, b: Point2| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let l2 = dx * dx + dy * dy;
        let t = if l2 > 0.0 {
            (((pt.x - a.x) * dx + (pt.y - a.y) * dy) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Point2::new(a.x + dx * t, a.y + dy * t)
    };
    chart.apart(p, nearest(p, r, s)) <= NODE_MERGE
        || chart.apart(q, nearest(q, r, s)) <= NODE_MERGE
        || chart.apart(r, nearest(r, p, q)) <= NODE_MERGE
        || chart.apart(s, nearest(s, p, q)) <= NODE_MERGE
}

fn uv_segment_seed(p: Point2, q: Point2, r: Point2, s: Point2) -> Option<(f64, f64)> {
    let a = (q.x - p.x, q.y - p.y);
    let b = (s.x - r.x, s.y - r.y);
    let det = a.0 * b.1 - a.1 * b.0;
    if !det.is_finite() || det.abs() <= f64::MIN_POSITIVE {
        return None;
    }
    let d = (r.x - p.x, r.y - p.y);
    let u = (d.0 * b.1 - d.1 * b.0) / det;
    let v = (d.0 * a.1 - d.1 * a.0) / det;
    (u.is_finite() && v.is_finite()).then_some((u.clamp(0.0, 1.0), v.clamp(0.0, 1.0)))
}

fn refine_uv_hit(
    one: &PCurve,
    other: &PCurve,
    seed: (f64, f64),
    chart: &Chart,
) -> Option<(f64, f64)> {
    let (mut t, mut s) = (seed.0.clamp(0.0, 1.0), seed.1.clamp(0.0, 1.0));
    let mut best = (f64::INFINITY, t, s);
    let mut lambda = 1e-8;
    for _ in 0..32 {
        let p = one.point_at(t);
        let q = other.point_at(s);
        let res = (
            chart.wrapped(chart.period.0, p.x - q.x),
            chart.wrapped(chart.period.1, p.y - q.y),
        );
        let err = chart.apart(p, q);
        if err < best.0 {
            best = (err, t, s);
        }
        if err <= 1e-3 {
            break;
        }
        let d1 = pcurve_derivative(one, t);
        let d2 = pcurve_derivative(other, s);
        let det = d1.0 * d2.1 - d2.0 * d1.1;
        let (mut dt, mut ds) = if det.is_finite() && det.abs() > 1e-14 {
            (
                -(res.0 * d2.1 - d2.0 * res.1) / det,
                (d1.0 * res.1 - res.0 * d1.1) / det,
            )
        } else {
            // Damped normal-equation fallback for shallow crossing angles.
            let j00 = d1.0 * d1.0 + d1.1 * d1.1;
            let j01 = -(d1.0 * d2.0 + d1.1 * d2.1);
            let j11 = d2.0 * d2.0 + d2.1 * d2.1;
            let g0 = d1.0 * res.0 + d1.1 * res.1;
            let g1 = -(d2.0 * res.0 + d2.1 * res.1);
            let scale = j00.max(j11).max(1e-12);
            let a00 = j00 + lambda * scale;
            let a11 = j11 + lambda * scale;
            let ndet = a00 * a11 - j01 * j01;
            if !ndet.is_finite() || ndet.abs() <= 1e-24 {
                break;
            }
            (-(a11 * g0 - j01 * g1) / ndet, -(a00 * g1 - j01 * g0) / ndet)
        };
        if !dt.is_finite() || !ds.is_finite() {
            break;
        }
        let reach = dt.abs().max(ds.abs());
        if reach > 0.25 {
            dt *= 0.25 / reach;
            ds *= 0.25 / reach;
        }
        let mut accepted = false;
        for _ in 0..8 {
            let nt = (t + dt).clamp(0.0, 1.0);
            let ns = (s + ds).clamp(0.0, 1.0);
            if chart.apart(one.point_at(nt), other.point_at(ns)) < err {
                t = nt;
                s = ns;
                lambda = (lambda * 0.3).max(1e-12);
                accepted = true;
                break;
            }
            dt *= 0.5;
            ds *= 0.5;
        }
        if !accepted {
            lambda = (lambda * 10.0).min(1e6);
            if lambda >= 1e6 {
                break;
            }
        }
    }
    (best.0 <= 12.0).then_some((best.1, best.2))
}

fn is_uv_crossing(one: &PCurve, other: &PCurve, at: f64, chart: &Chart) -> bool {
    const STEP: f64 = 1e-3;
    let mut off = 0usize;
    for dir in [-STEP, STEP] {
        let probe = one.point_at((at + dir).clamp(0.0, 1.0));
        let apart = nearest_parameter(other, probe, chart)
            .is_none_or(|t| chart.apart(other.point_at(t), probe) > NODE_MERGE);
        if apart {
            off += 1;
        }
    }
    let at_end = at <= STEP || at >= 1.0 - STEP;
    off == 2 || (at_end && off == 1)
}

// ---------------------------------------------------------------------------------------------
// Synchronized 3D/2D arc splitting & derivative-ordered cycle tracing
// ---------------------------------------------------------------------------------------------

fn append_nurbs_arcs(
    source: &Source,
    chart: &Chart,
    nodes: &mut Nodes,
    arcs: &mut Vec<Arc>,
) -> Result<(), FaceSplitError> {
    let mut params = vec![0.0];
    let mut interior: Vec<f64> = source
        .params
        .iter()
        .copied()
        .filter(|&p| p > 1e-8 && p < 1.0 - 1e-8)
        .collect();
    interior.sort_by(f64::total_cmp);
    interior.dedup_by(|a, b| (*a - *b).abs() <= 1e-8);
    params.extend(interior);
    params.push(1.0);

    if source.closed {
        let start_pt = source.pcurve.point_at(0.0);
        let end_pt = source.pcurve.point_at(1.0);
        let seam_node = nodes.node(start_pt, source.curve.point_at(0.0), chart);
        let distinct_interior = params[1..params.len() - 1].iter().any(|&p| {
            let pt = source.pcurve.point_at(p);
            let n = nodes.node(pt, source.curve.point_at(p), chart);
            n != seam_node && chart.apart(pt, start_pt) > 1.0 && chart.apart(pt, end_pt) > 1.0
        });
        if !distinct_interior {
            params = vec![0.0, 0.5, 1.0];
        }
    }

    for pair in params.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to - from <= 1e-10 {
            continue;
        }
        let one = nodes.node(
            source.pcurve.point_at(from),
            source.curve.point_at(from),
            chart,
        );
        let other = nodes.node(source.pcurve.point_at(to), source.curve.point_at(to), chart);
        if one == other {
            continue;
        }
        let pcurve = sub_pcurve(&source.pcurve, from, to)?;
        if arcs.iter().any(|arc| {
            let same = arc.from == one && arc.to == other;
            (same || (arc.from == other && arc.to == one))
                && (same_chord(&arc.pcurve, &pcurve, same, chart)
                    || same_spline_arc(&arc.pcurve, &pcurve, same, chart))
        }) {
            continue;
        }
        let curve = sub_curve(&source.curve, from, to)?;
        arcs.push(Arc {
            from: one,
            to: other,
            curve,
            pcurve,
            tolerance: source.tolerance,
        });
    }
    Ok(())
}

fn same_spline_arc(a: &PCurve, b: &PCurve, same: bool, chart: &Chart) -> bool {
    (0..=8).all(|k| {
        let t = k as f64 / 8.0;
        let u = if same { t } else { 1.0 - t };
        chart.apart(a.point_at(t), b.point_at(u)) <= 2.0
    })
}

fn nurbs_half_key(arc: &Arc, forward: bool) -> (i64, f64, f64) {
    let t = if forward { 0.0 } else { 1.0 };
    let sign = if forward { 1.0 } else { -1.0 };
    let (d1, d2) = pcurve_d2(&arc.pcurve, t);
    let tx = d1.0 * sign;
    let ty = d1.1 * sign;
    let speed = tx.hypot(ty);
    let angle = if speed > 1e-14 {
        ty.atan2(tx)
    } else {
        let p0 = arc.pcurve.point_at(t);
        let p1 = arc.pcurve.point_at(if forward { 1e-4 } else { 1.0 - 1e-4 });
        (p1.y - p0.y).atan2(p1.x - p0.x)
    };
    let curvature = if speed > 1e-14 {
        (tx * d2.1 - ty * d2.0) / (speed * speed * speed)
    } else {
        0.0
    };
    let full = std::f64::consts::TAU;
    let angle = angle.rem_euclid(full);
    let bucket = (angle / 1e-9).round() as i64 % (full / 1e-9).round() as i64;
    (bucket, curvature, angle)
}

fn trace_nurbs_cycles(arcs: &[Arc], node_count: usize) -> Vec<Vec<usize>> {
    let halves = arcs.len() * 2;
    let mut outgoing: Vec<Vec<usize>> = vec![Vec::new(); node_count];
    for half in 0..halves {
        let start = if half.is_multiple_of(2) {
            arcs[half / 2].from
        } else {
            arcs[half / 2].to
        };
        outgoing[start].push(half);
    }
    let keys: Vec<(i64, f64, f64)> = (0..halves)
        .map(|half| nurbs_half_key(&arcs[half / 2], half.is_multiple_of(2)))
        .collect();
    for list in &mut outgoing {
        list.sort_by(|one, other| {
            keys[*one]
                .0
                .cmp(&keys[*other].0)
                .then(keys[*one].1.total_cmp(&keys[*other].1))
                .then(keys[*one].2.total_cmp(&keys[*other].2))
                .then(one.cmp(other))
        });
    }
    let mut position = vec![0usize; halves];
    for list in &outgoing {
        for (idx, &half) in list.iter().enumerate() {
            position[half] = idx;
        }
    }
    let mut next = vec![0usize; halves];
    for half in 0..halves {
        let end = if half.is_multiple_of(2) {
            arcs[half / 2].to
        } else {
            arcs[half / 2].from
        };
        let list = &outgoing[end];
        let back = position[half ^ 1];
        next[half] = list[(back + list.len() - 1) % list.len()];
    }
    let mut visited = vec![false; halves];
    let mut cycles = Vec::new();
    for half in 0..halves {
        if visited[half] {
            continue;
        }
        let mut cycle = Vec::new();
        let mut current = half;
        while !visited[current] {
            visited[current] = true;
            if cycle.last() == Some(&(current ^ 1)) {
                cycle.pop();
            } else {
                cycle.push(current);
            }
            current = next[current];
        }
        let mut head = 0;
        while head < cycle.len() && cycle[head] == (cycle[cycle.len() - 1] ^ 1) {
            head += 1;
            cycle.pop();
        }
        if head < cycle.len() {
            cycle.drain(..head);
            cycles.push(cycle);
        }
    }
    cycles
}

// ---------------------------------------------------------------------------------------------
// Sheet assembly with vertex-endpoint tolerance closure and pcurve::agrees verification
// ---------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn assemble_nurbs_sheet(
    face: &Face,
    surface: &SurfaceDef,
    cycles: &[Vec<usize>],
    faces: &[usize],
    holes: &[Vec<usize>],
    arcs: &[Arc],
    nodes: &Nodes,
    turned: bool,
    face_id: EntityId,
    tolerance: Tolerance,
) -> Result<FaceSplitResult, FaceSplitError> {
    let mut selected: Vec<usize> = faces
        .iter()
        .chain(holes.iter().flatten())
        .copied()
        .collect();
    selected.sort_unstable();
    selected.dedup();

    let mut builder = Builder::new().journalled();
    let mut node_ids: BTreeMap<usize, EntityId> = BTreeMap::new();
    for &cycle in &selected {
        for &half in &cycles[cycle] {
            let arc = &arcs[half / 2];
            for node in [arc.from, arc.to] {
                node_ids.entry(node).or_insert_with(|| builder.id());
            }
        }
    }

    let mut arcs_used: Vec<usize> = Vec::new();
    for &cycle in &selected {
        for &half in &cycles[cycle] {
            arcs_used.push(half / 2);
        }
    }
    arcs_used.sort_unstable();
    arcs_used.dedup();

    let mut curves: Vec<CurveDef> = Vec::with_capacity(arcs_used.len());
    let mut edges: Vec<Edge> = Vec::with_capacity(arcs_used.len());
    let mut edge_of_arc: BTreeMap<usize, EntityId> = BTreeMap::new();
    let mut arc_tol: BTreeMap<usize, f64> = BTreeMap::new();
    let mut node_tol: BTreeMap<usize, f64> = BTreeMap::new();
    let base_tol = tolerance.linear();
    let face_admit = base_tol.max(face.tolerance.linear());

    for &index in &arcs_used {
        let arc = &arcs[index];
        let p_from = nodes.points[arc.from].point;
        let p_to = nodes.points[arc.to].point;
        let mut edge_tol = base_tol;
        // Verify `pcurve::agrees` strictly; widen honestly within `base_tol * 16` when dense
        // sampling reveals a small residual (e.g. smooth spline mid-span), and respect pre-existing
        // `face.tolerance` for blend/parting rails that pass `pcurve::agrees`.
        if !pcurve::agrees(surface, &arc.curve, &arc.pcurve, edge_tol) {
            let cap = face_admit.max(base_tol * 16.0);
            if pcurve::agrees(surface, &arc.curve, &arc.pcurve, cap) {
                let measured = worst_sync_error(surface, &arc.curve, &arc.pcurve);
                edge_tol = if measured.is_finite() && measured <= cap {
                    (measured * 1.1).max(base_tol)
                } else {
                    cap
                };
            } else {
                return Err(FaceSplitError::SplitCurveOffSurface { index });
            }
        } else {
            let measured = worst_sync_error(surface, &arc.curve, &arc.pcurve);
            if measured.is_finite() && measured > edge_tol && measured <= base_tol * 16.0 {
                edge_tol = measured * 1.1;
            }
        }
        arc_tol.insert(index, edge_tol);
        let d_from = crate::validate::distance_to_curve(&arc.curve, p_from);
        let d_to = crate::validate::distance_to_curve(&arc.curve, p_to);
        node_tol
            .entry(arc.from)
            .and_modify(|v| *v = v.max(d_from * 1.05).max(edge_tol))
            .or_insert_with(|| (d_from * 1.05).max(edge_tol));
        node_tol
            .entry(arc.to)
            .and_modify(|v| *v = v.max(d_to * 1.05).max(edge_tol))
            .or_insert_with(|| (d_to * 1.05).max(edge_tol));

        let id = builder.id();
        curves.push(arc.curve.clone());
        edges.push(Edge {
            id,
            curve: CurveRef(curves.len() - 1),
            vertices: [node_ids[&arc.from], node_ids[&arc.to]],
            tolerance: tolerance.with_linear(edge_tol).unwrap_or(tolerance),
        });
        edge_of_arc.insert(index, id);
    }

    let mut vertices: Vec<Vertex> = node_ids
        .iter()
        .map(|(&node, &id)| {
            let vtol = node_tol
                .get(&node)
                .copied()
                .unwrap_or(base_tol)
                .max(base_tol);
            Vertex {
                id,
                point: nodes.points[node].point,
                tolerance: tolerance.with_linear(vtol).unwrap_or(tolerance),
            }
        })
        .collect();

    let mut face_ids: Vec<EntityId> = Vec::new();
    let mut faces_out: Vec<Face> = Vec::new();
    for (slot, cycle) in faces.iter().enumerate() {
        let id = builder.id();
        face_ids.push(id);
        let mut face_lin = base_tol;
        for &half in cycles[*cycle]
            .iter()
            .chain(holes[slot].iter().flat_map(|&h| cycles[h].iter()))
        {
            if let Some(&t) = arc_tol.get(&(half / 2)) {
                face_lin = face_lin.max(t);
            }
        }
        let mut loops = vec![nurbs_loop_of(
            &cycles[*cycle],
            arcs,
            &edge_of_arc,
            false,
            turned,
        )];
        for hole in &holes[slot] {
            loops.push(nurbs_loop_of(
                &cycles[*hole],
                arcs,
                &edge_of_arc,
                true,
                turned,
            ));
        }
        faces_out.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: face.sense,
            loops,
            domain: None,
            tolerance: tolerance.with_linear(face_lin).unwrap_or(tolerance),
        });
    }
    let sheet_edge_max = edges
        .iter()
        .map(|e| e.tolerance.linear())
        .fold(base_tol, f64::max);
    for edge in &mut edges {
        edge.tolerance.widen_linear(sheet_edge_max);
    }
    for vertex in &mut vertices {
        vertex.tolerance.widen_linear(sheet_edge_max);
    }

    edges.sort_by_key(|e| e.id.value());
    vertices.sort_by_key(|v| v.id.value());
    let sheet = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(faces_out)],
        edges,
        vertices,
        surfaces: vec![surface.clone()],
        curves,
        tolerance,
    };
    let mut journal = builder.take_journal().unwrap_or_default();
    journal.split(face_id, face_ids.clone());
    crate::validate::validate(&sheet).map_err(|error| FaceSplitError::Topology(error.check()))?;
    Ok(FaceSplitResult {
        sheet,
        face_ids,
        journal,
    })
}

fn worst_sync_error(surface: &SurfaceDef, curve: &CurveDef, pcurve: &PCurve) -> f64 {
    let mut worst = 0.0_f64;
    let mut check = |t: f64| {
        let uv = pcurve.point_at(t);
        let on_surf = surface.eval(uv.x, uv.y).point;
        worst = worst.max(on_surf.distance(curve.point_at(t)));
    };
    // Under ADR 0037, a degree-1 sampled rim (`PCurve::Nurbs2` with degree 1) paired with a
    // curved 3D rim only claims exact agreement at its knot vertices (matching `pcurve::agrees`).
    if let PCurve::Nurbs2(spline) = pcurve
        && spline.degree == 1
        && !matches!(curve, CurveDef::Nurbs(c) if c.degree == 1)
    {
        let [lo, hi] = spline.domain();
        let len = hi - lo;
        if len > 0.0 {
            for index in 0..spline.control.len() {
                if let Some(&knot) = spline.knots.get(index + 1)
                    && knot.is_finite()
                {
                    check(((knot - lo) / len).clamp(0.0, 1.0));
                }
            }
            return worst;
        }
    }
    for step in 0..=64 {
        check(step as f64 / 64.0);
    }
    if let CurveDef::Nurbs(spline) = curve {
        let [lo, hi] = spline.domain();
        let len = hi - lo;
        if len > 0.0 {
            for pair in spline.knots.windows(2) {
                let (a, b) = (pair[0].max(lo), pair[1].min(hi));
                if b - a <= 1e-12 {
                    continue;
                }
                for frac in [0.25, 0.5, 0.75] {
                    check(((a + (b - a) * frac) - lo) / len);
                }
            }
        }
    }
    worst
}

fn nurbs_loop_of(
    cycle: &[usize],
    arcs: &[Arc],
    edge_of_arc: &BTreeMap<usize, EntityId>,
    internal: bool,
    turned: bool,
) -> Loop {
    let walking: Vec<usize> = if turned {
        cycle.iter().rev().map(|half| half ^ 1).collect()
    } else {
        cycle.to_vec()
    };
    let coedges = walking
        .iter()
        .map(|half| {
            let index = half / 2;
            Coedge {
                edge: edge_of_arc[&index],
                sense: if half.is_multiple_of(2) {
                    Sense::Forward
                } else {
                    Sense::Reversed
                },
                pcurve: Some(arcs[index].pcurve.clone()),
            }
        })
        .collect();
    Loop {
        coedges,
        split: None,
        internal,
    }
}

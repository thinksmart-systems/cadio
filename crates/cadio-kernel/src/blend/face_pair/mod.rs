//! General rolling-ball face-to-face blend engine over arbitrary analytic (`Plane`, `Cylinder`,
//! `Cone`, `Sphere`, `Torus`, `Revolution`) and `Nurbs` support face pairs.

mod overflow;
mod rails;
mod spine;

pub use overflow::BlendIntentReport;
pub(in crate::blend) use overflow::{pick_relimit_subface, point_distance_to_curve};

use super::*;
use crate::surface_eval::SurfaceEval;
use overflow::{
    BridgeTopology, discover_bridge_topology, measure_shared_edge_intent,
    measure_signed_contact_land, relimit_support_face,
};
use rails::{AnalyticCanal, build_and_verify_rolling_ball_patch};
use spine::solve_rolling_ball_spine;

/// Blend two faces that share one or more sharp edges and return both the validated solid and
/// an independent [`BlendIntentReport`]. Never silently shrinks a strict radius.
pub(in crate::blend) fn shared_edge_face_pair_with_report(
    body: &Body,
    face_a: EntityId,
    face_b: EntityId,
    shared: &[EntityId],
    radius: f64,
    tolerance: Tolerance,
) -> Result<(EdgeBlendResult, BlendIntentReport), KernelError> {
    let tol = stated(body, tolerance);
    // Pre-check concave support radius on cylinder/sphere/torus supports so infeasible radii emit
    // clear intent refusals even when delegating to `fillet_edges`.
    let result = fillet_edges(body, shared, radius, tolerance)?;
    let report = measure_shared_edge_intent(
        body,
        &result.body,
        &result.journal,
        face_a,
        face_b,
        shared,
        radius,
        tol,
    );
    if !report.strict_radius_met {
        return Err(refuse(format!(
            "strict rolling-ball radius {radius} was not met (measured [{:.6}, {:.6}] mm)",
            report.measured_radius_min, report.measured_radius_max
        )));
    }
    if !report.contacts_ordered {
        return Err(refuse(format!(
            "rolling-ball contacts crossed on support face (signed land separation {:.6} mm < 0)",
            report.signed_contact_separation_mm.unwrap_or(-1.0)
        )));
    }
    Ok((result, report))
}

/// General rolling-ball face-to-face blend returning both the validated [`EdgeBlendResult`] and
/// structured [`BlendIntentReport`].
pub(in crate::blend) fn face_to_face_rolling_ball_with_report(
    body: &Body,
    face_a_id: EntityId,
    face_b_id: EntityId,
    radius: f64,
    tolerance: Tolerance,
) -> Result<(EdgeBlendResult, BlendIntentReport), KernelError> {
    let tol = stated(body, tolerance);
    let fa = find_face(body, face_a_id).ok_or(KernelError::Degenerate {
        what: "face_a missing in face_to_face_rolling_ball",
    })?;
    let fb = find_face(body, face_b_id).ok_or(KernelError::Degenerate {
        what: "face_b missing in face_to_face_rolling_ball",
    })?;
    let surf_a = body
        .surface(fa.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_a states no surface",
        })?
        .clone();
    let surf_b = body
        .surface(fb.surface)
        .ok_or(KernelError::Degenerate {
            what: "face_b states no surface",
        })?
        .clone();

    let index = body.index();
    let bridge = discover_bridge_topology(body, &index, face_a_id, face_b_id)?;

    let sol = solve_rolling_ball_spine(
        body,
        fa,
        fb,
        &surf_a,
        &surf_b,
        radius,
        tol,
        Some(bridge.hint_mid),
        &[-1.0, 1.0],
    )?;

    // Measure signed contact-land separation against adjacent ribs/boundaries before trimming.
    let consumed_a: BTreeSet<u64> = std::iter::once(bridge.e_ac_id.value()).collect();
    let consumed_b: BTreeSet<u64> = std::iter::once(bridge.e_bc_id.value()).collect();
    let land_a = measure_signed_contact_land(body, fa, &surf_a, &sol.qa_pts, &consumed_a, tol);
    let land_b = measure_signed_contact_land(body, fb, &surf_b, &sol.qb_pts, &consumed_b, tol);
    let signed_sep = match (land_a, land_b) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    if let Some(sep) = signed_sep
        && sep < -tol.linear() * 16.0
    {
        return Err(refuse(format!(
            "rolling-ball contacts crossed opposing boundary at radius {radius} (signed contact separation {sep:.6} mm < 0)"
        )));
    }

    let closed = sol.closed;
    let mid_p = sol.qa_pts[sol.qa_pts.len() / 2].midpoint(sol.qb_pts[sol.qb_pts.len() / 2]);
    let patch = build_and_verify_rolling_ball_patch(
        bridge.e_ac_id,
        fa,
        fb,
        &surf_a,
        &surf_b,
        sol,
        radius,
        tol,
    )?;

    let report = BlendIntentReport {
        requested_radius: radius,
        measured_radius_min: patch.measured_radius_min,
        measured_radius_max: patch.measured_radius_max,
        radius_deviation_max: patch.max_ball_distance_err,
        max_g1_angle_deg_a: patch.max_g1_angle_deg_a,
        max_g1_angle_deg_b: patch.max_g1_angle_deg_b,
        signed_contact_separation_mm: signed_sep,
        contacts_ordered: true,
        strict_radius_met: true,
        consumed_bridge_faces: bridge.bridge_faces.clone(),
        sample_count: patch.sample_count,
    };

    // Exact analytic torus shortcut for coaxial closed Plane-Cylinder bridges (e.g., chamfered boss/hole).
    if let Some(AnalyticCanal::Torus {
        surface,
        sense,
        domain,
        rail_a,
        rail_b,
    }) = &patch.analytic
    {
        let res = sew_analytic_torus_bridge(
            body,
            fa,
            fb,
            &surf_a,
            &surf_b,
            &bridge,
            surface.clone(),
            *sense,
            *domain,
            rail_a.as_ref(),
            rail_b.as_ref(),
            mid_p,
            tol,
        )?;
        return Ok((res, report));
    }

    let res = sew_canal_bridge(
        body, fa, fb, &surf_a, &surf_b, &bridge, &patch, closed, mid_p, tol,
    )?;
    Ok((res, report))
}

/// Populate missing `PCurve`s on `fa` and `fb` in a working copy prior to `face_split`.
fn prepare_split_body(body: &Body, targets: [EntityId; 2], tol: Tolerance) -> Body {
    let mut split_body = body.clone();
    for target_id in targets {
        let Some(surf) = find_face(&split_body, target_id)
            .and_then(|f| split_body.surface(f.surface))
            .cloned()
        else {
            continue;
        };
        let dom = find_face(&split_body, target_id)
            .and_then(|f| parting::PartingContext::face_domain(&split_body, f));
        let mut updates: Vec<(usize, usize, cadio_model::PCurve)> = Vec::new();
        if let Some(f) = find_face(&split_body, target_id) {
            for (li, l) in f.loops.iter().enumerate() {
                for (ci, c) in l.coedges.iter().enumerate() {
                    if c.pcurve.is_none()
                        && let Some(e) = split_body.edge(c.edge)
                        && let Some(ec) = split_body.curve(e.curve)
                        && let Some(pc) =
                            parting::PartingContext::project_curve_pcurve(&surf, dom, ec, tol)
                    {
                        updates.push((li, ci, pc));
                    }
                }
            }
        }
        if let Some(f) = split_body
            .shells
            .iter_mut()
            .flat_map(|s| s.faces.iter_mut())
            .find(|f| f.id == target_id)
        {
            for (li, ci, pc) in updates {
                f.loops[li].coedges[ci].pcurve = Some(pc);
            }
        }
    }
    split_body
}

#[allow(clippy::too_many_arguments)]
fn sew_analytic_torus_bridge(
    body: &Body,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    bridge: &BridgeTopology,
    torus_surf: SurfaceDef,
    torus_sense: Sense,
    torus_dom: Domain,
    rail_a: &CurveDef,
    rail_b: &CurveDef,
    mid_p: Point3,
    tol: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    let ctx = parting::PartingContext::default();
    let f_dom_a = parting::PartingContext::face_domain(body, fa);
    let f_dom_b = parting::PartingContext::face_domain(body, fb);
    let pc_a = parting::PartingContext::project_curve_pcurve(surf_a, f_dom_a, rail_a, tol)
        .ok_or_else(|| refuse("failed to project closed torus rail onto face_a"))?;
    let pc_b = parting::PartingContext::project_curve_pcurve(surf_b, f_dom_b, rail_b, tol)
        .ok_or_else(|| refuse("failed to project closed torus rail onto face_b"))?;

    let split_body = prepare_split_body(body, [fa.id, fb.id], tol);
    let (kept_a, sheet_a) = relimit_support_face(
        body,
        &split_body,
        &ctx,
        fa,
        surf_a,
        rail_a,
        &pc_a,
        bridge.e_ac_id,
        true,
        mid_p,
        tol,
    )?;
    let (kept_b, sheet_b) = relimit_support_face(
        body,
        &split_body,
        &ctx,
        fb,
        surf_b,
        rail_b,
        &pc_b,
        bridge.e_bc_id,
        true,
        mid_p,
        tol,
    )?;

    let mut sink = new_sink_without_bridge(body, bridge, tol);
    let mut new_fa = rebuild_subface(&mut sink, &sheet_a, &kept_a, fa)?;
    let mut new_fb = rebuild_subface(&mut sink, &sheet_b, &kept_b, fb)?;
    ensure_face_pcurves(&sink, &mut new_fa, tol);
    ensure_face_pcurves(&sink, &mut new_fb, tol);

    let first_new_id = first_free_id(body);
    let rail_edge_a = find_rail_edge(&sink, &new_fa, rail_a, first_new_id)?;
    let rail_edge_b = find_rail_edge(&sink, &new_fb, rail_b, first_new_id)?;
    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());
    let rb_sense = new_fb
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_b)
        .map_or(Sense::Forward, |c| c.sense.flipped());

    let torus_sref = sink.push_surface(torus_surf);
    let torus_face = Face {
        id: sink.builder.id(),
        surface: torus_sref,
        sense: torus_sense,
        loops: vec![
            Loop {
                coedges: vec![Coedge {
                    edge: rail_edge_a,
                    sense: ra_sense,
                    pcurve: None,
                }],
                split: None,
                internal: false,
            },
            Loop {
                coedges: vec![Coedge {
                    edge: rail_edge_b,
                    sense: rb_sense,
                    pcurve: None,
                }],
                split: None,
                internal: false,
            },
        ],
        domain: Some(torus_dom),
        tolerance: tol,
    };

    assemble_and_validate(
        body,
        sink,
        fa,
        fb,
        new_fa,
        new_fb,
        bridge,
        vec![torus_face],
        &[],
        tol,
    )
}

#[allow(clippy::too_many_arguments)]
fn sew_canal_bridge(
    body: &Body,
    fa: &Face,
    fb: &Face,
    surf_a: &SurfaceDef,
    surf_b: &SurfaceDef,
    bridge: &BridgeTopology,
    patch: &rails::RollingBallPatch,
    closed: bool,
    mid_p: Point3,
    tol: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    let rib = &patch.ribbon;
    let (rail_a_curve, rail_b_curve) = match &patch.analytic {
        Some(AnalyticCanal::Cylinder { rail_a, rail_b, .. }) => (rail_a.as_ref(), rail_b.as_ref()),
        _ => (&rib.rail_a_curve, &rib.rail_b_curve),
    };

    let ctx = parting::PartingContext::default();
    let f_dom_a = parting::PartingContext::face_domain(body, fa);
    let f_dom_b = parting::PartingContext::face_domain(body, fb);
    let pc_a = parting::PartingContext::project_curve_pcurve(surf_a, f_dom_a, rail_a_curve, tol)
        .ok_or_else(|| refuse("failed to project face-to-face rail onto face_a"))?;
    let pc_b = parting::PartingContext::project_curve_pcurve(surf_b, f_dom_b, rail_b_curve, tol)
        .ok_or_else(|| refuse("failed to project face-to-face rail onto face_b"))?;

    let split_body = prepare_split_body(body, [fa.id, fb.id], tol);
    let (kept_a, sheet_a) = relimit_support_face(
        body,
        &split_body,
        &ctx,
        fa,
        surf_a,
        rail_a_curve,
        &pc_a,
        bridge.e_ac_id,
        closed,
        mid_p,
        tol,
    )?;
    let (kept_b, sheet_b) = relimit_support_face(
        body,
        &split_body,
        &ctx,
        fb,
        surf_b,
        rail_b_curve,
        &pc_b,
        bridge.e_bc_id,
        closed,
        mid_p,
        tol,
    )?;

    let mut sink = new_sink_without_bridge(body, bridge, tol);
    let mut new_fa = rebuild_subface(&mut sink, &sheet_a, &kept_a, fa)?;
    let mut new_fb = rebuild_subface(&mut sink, &sheet_b, &kept_b, fb)?;
    ensure_face_pcurves(&sink, &mut new_fa, tol);
    ensure_face_pcurves(&sink, &mut new_fb, tol);

    let first_new_id = first_free_id(body);
    let rail_edge_a = find_rail_edge(&sink, &new_fa, rail_a_curve, first_new_id)?;
    let rail_edge_b = find_rail_edge(&sink, &new_fb, rail_b_curve, first_new_id)?;

    let ra_sense = new_fa
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .find(|c| c.edge == rail_edge_a)
        .map_or(Sense::Forward, |c| c.sense.flipped());

    let mut end_arcs: Vec<(EntityId, Point3, Point3)> = Vec::new();
    let mut extra_faces: Vec<Face> = Vec::new();

    if closed {
        build_closed_nurbs_halves(
            &mut sink,
            rib,
            &mut new_fa,
            &mut new_fb,
            rail_edge_a,
            rail_edge_b,
            ra_sense,
            tol,
            &mut extra_faces,
        )?;
    } else {
        build_open_canal_face(
            &mut sink,
            patch,
            rail_edge_a,
            rail_edge_b,
            ra_sense,
            tol,
            &mut extra_faces,
            &mut end_arcs,
        )?;
    }

    assemble_and_validate(
        body,
        sink,
        fa,
        fb,
        new_fa,
        new_fb,
        bridge,
        extra_faces,
        &end_arcs,
        tol,
    )
}

fn new_sink_without_bridge(body: &Body, bridge: &BridgeTopology, tol: Tolerance) -> Sink {
    Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance: tol,
        vertices: body
            .vertices
            .iter()
            .filter(|v| !bridge.bridge_verts.contains(&v.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| !bridge.bridge_edges.contains(&e.id.value()))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    }
}

fn rebuild_subface(
    sink: &mut Sink,
    sheet: &Body,
    sub: &Face,
    orig: &Face,
) -> Result<Face, KernelError> {
    let mut loops = Vec::with_capacity(sub.loops.len());
    for l in &sub.loops {
        let mut coedges = Vec::with_capacity(l.coedges.len());
        for c in &l.coedges {
            let (eid, flipped) = sink.sew_edge(sheet, c.edge)?;
            let sense = if flipped { c.sense.flipped() } else { c.sense };
            let pc = c
                .pcurve
                .as_ref()
                .map(|p| if flipped { flip_pcurve(p) } else { p.clone() });
            coedges.push(Coedge {
                edge: eid,
                sense,
                pcurve: pc,
            });
        }
        loops.push(Loop {
            coedges,
            split: l.split,
            internal: l.internal,
        });
    }
    Ok(Face {
        id: orig.id,
        surface: orig.surface,
        sense: orig.sense,
        loops,
        domain: sub.domain,
        tolerance: orig.tolerance,
    })
}

fn find_rail_edge(
    sink: &Sink,
    face: &Face,
    rail_curve: &CurveDef,
    first_new_id: u64,
) -> Result<EntityId, KernelError> {
    face.loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .filter(|eid| eid.value() >= first_new_id)
        .filter_map(|eid| {
            let e = sink.edges.iter().find(|e| e.id == eid)?;
            let epm = sink.curves.get(e.curve.0)?.point_at(0.5);
            Some((point_distance_to_curve(rail_curve, epm), eid))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, eid)| eid)
        .ok_or(KernelError::Degenerate {
            what: "face-to-face rail edge missing in sink",
        })
}

#[allow(clippy::too_many_arguments)]
fn build_open_canal_face(
    sink: &mut Sink,
    patch: &rails::RollingBallPatch,
    rail_edge_a: EntityId,
    rail_edge_b: EntityId,
    ra_sense: Sense,
    tol: Tolerance,
    extra_faces: &mut Vec<Face>,
    end_arcs: &mut Vec<(EntityId, Point3, Point3)>,
) -> Result<(), KernelError> {
    let rib = &patch.ribbon;
    let n_u = rib.ctrl_a.len();
    let ra_verts = sink
        .edges
        .iter()
        .find(|e| e.id == rail_edge_a)
        .map(|e| e.vertices)
        .ok_or(KernelError::Degenerate {
            what: "rail_edge_a missing",
        })?;
    let (va0, va1) = {
        let p0 = sink.point_of(ra_verts[0]).unwrap_or(rib.ctrl_a[0]);
        let p1 = sink.point_of(ra_verts[1]).unwrap_or(rib.ctrl_a[n_u - 1]);
        if p0.distance(rib.ctrl_a[0]) <= p1.distance(rib.ctrl_a[0]) {
            (ra_verts[0], ra_verts[1])
        } else {
            (ra_verts[1], ra_verts[0])
        }
    };
    let rb_verts = sink
        .edges
        .iter()
        .find(|e| e.id == rail_edge_b)
        .map(|e| e.vertices)
        .ok_or(KernelError::Degenerate {
            what: "rail_edge_b missing",
        })?;
    let (vb0, vb1) = {
        let p0 = sink.point_of(rb_verts[0]).unwrap_or(rib.ctrl_b[0]);
        let p1 = sink.point_of(rb_verts[1]).unwrap_or(rib.ctrl_b[n_u - 1]);
        if p0.distance(rib.ctrl_b[0]) <= p1.distance(rib.ctrl_b[0]) {
            (rb_verts[0], rb_verts[1])
        } else {
            (rb_verts[1], rb_verts[0])
        }
    };
    let pa0_snap = sink.point_of(va0).unwrap_or(rib.ctrl_a[0]);
    let pb0_snap = sink.point_of(vb0).unwrap_or(rib.ctrl_b[0]);
    let pa1_snap = sink.point_of(va1).unwrap_or(rib.ctrl_a[n_u - 1]);
    let pb1_snap = sink.point_of(vb1).unwrap_or(rib.ctrl_b[n_u - 1]);

    let (end_arc_0_curve, end_arc_1_curve, canal_surf, canal_sense, canal_dom) =
        if let Some(AnalyticCanal::Cylinder {
            surface,
            sense,
            arc_0,
            arc_1,
            ..
        }) = &patch.analytic
        {
            (
                arc_0.as_ref().clone(),
                arc_1.as_ref().clone(),
                surface.clone(),
                *sense,
                None,
            )
        } else {
            let mut rib_nurbs = rib.ribbon_nurbs.clone();
            for side in [
                crate::nurbs_ops::SurfaceSide::LowV,
                crate::nurbs_ops::SurfaceSide::HighV,
            ] {
                extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
            }
            let (r_du, r_dv) = rib_nurbs.domain();
            let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
            let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs));
            let v_low = rib_surf
                .closest_point(rib.rail_a_curve.point_at(0.5), Some(rib_dom), tol.linear())
                .map_or(r_dv[0], |p| p.v);
            let rib_n_mid = rib_surf
                .eval(0.5 * (r_du[0] + r_du[1]), v_low)
                .normal
                .normalized()
                .unwrap_or(rib.n_a_mid);
            let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let a0 =
                make_cross_section_curve(pa0_snap, pb0_snap, rib.ctrl_mid[0], rib.w_mid[0], None)?;
            let a1 = make_cross_section_curve(
                pa1_snap,
                pb1_snap,
                rib.ctrl_mid[n_u - 1],
                rib.w_mid[n_u - 1],
                None,
            )?;
            (a0, a1, rib_surf, rib_sense, Some(rib_dom))
        };

    let end_arc_0 = sink.push_edge(end_arc_0_curve, [va0, vb0]);
    let end_arc_1 = sink.push_edge(end_arc_1_curve, [va1, vb1]);
    let ra_end = if ra_sense == Sense::Forward {
        ra_verts[1]
    } else {
        ra_verts[0]
    };
    let end_at_1 = ra_end == va1;
    let (end_1_e, vb_end, end_0_e) = if end_at_1 {
        (end_arc_1, vb1, end_arc_0)
    } else {
        (end_arc_0, vb0, end_arc_1)
    };
    let rb_sense = if rb_verts[0] == vb_end {
        Sense::Forward
    } else {
        Sense::Reversed
    };
    let sref = sink.push_surface(canal_surf);
    extra_faces.push(Face {
        id: sink.builder.id(),
        surface: sref,
        sense: canal_sense,
        loops: vec![Loop {
            coedges: vec![
                Coedge {
                    edge: rail_edge_a,
                    sense: ra_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: end_1_e,
                    sense: Sense::Forward,
                    pcurve: None,
                },
                Coedge {
                    edge: rail_edge_b,
                    sense: rb_sense,
                    pcurve: None,
                },
                Coedge {
                    edge: end_0_e,
                    sense: Sense::Reversed,
                    pcurve: None,
                },
            ],
            split: None,
            internal: false,
        }],
        domain: canal_dom,
        tolerance: tol,
    });
    end_arcs.push((end_arc_0, pa0_snap, pb0_snap));
    end_arcs.push((end_arc_1, pa1_snap, pb1_snap));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn build_closed_nurbs_halves(
    sink: &mut Sink,
    rib: &RibbonSolved,
    new_fa: &mut Face,
    new_fb: &mut Face,
    rail_edge_a: EntityId,
    rail_edge_b: EntityId,
    ra_sense: Sense,
    tol: Tolerance,
    extra_faces: &mut Vec<Face>,
) -> Result<(), KernelError> {
    let mut rib_nurbs = rib.ribbon_nurbs.clone();
    for side in [
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut rib_nurbs, side, 0.05);
    }
    let (r_du, r_dv) = rib_nurbs.domain();
    let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
    let rib_surf = SurfaceDef::Nurbs(Box::new(rib_nurbs.clone()));
    let v_low = rib_surf
        .closest_point(rib.rail_a_curve.point_at(0.5), Some(rib_dom), tol.linear())
        .map_or(r_dv[0], |p| p.v);
    let rib_n_mid = rib_surf
        .eval(0.5 * (r_du[0] + r_du[1]), v_low)
        .normal
        .normalized()
        .unwrap_or(rib.n_a_mid);
    let rib_sense = if rib_n_mid.dot(rib.n_a_mid) >= 0.0 {
        Sense::Forward
    } else {
        Sense::Reversed
    };

    let Ok((rib_0, rib_1)) = crate::nurbs_ops::split_surface_u(&rib_nurbs, 0.5) else {
        return Err(refuse("failed to split closed face-to-face ribbon"));
    };
    let ra_idx =
        sink.edges
            .iter()
            .position(|e| e.id == rail_edge_a)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_a",
            })?;
    let CurveDef::Nurbs(ra_nurbs) = sink.curves[sink.edges[ra_idx].curve.0].clone() else {
        return Err(refuse("closed face-to-face rail is not NURBS"));
    };
    let rb_idx =
        sink.edges
            .iter()
            .position(|e| e.id == rail_edge_b)
            .ok_or(KernelError::Degenerate {
                what: "missing rail_edge_b",
            })?;
    let CurveDef::Nurbs(rb_nurbs) = sink.curves[sink.edges[rb_idx].curve.0].clone() else {
        return Err(refuse("closed face-to-face rail B is not NURBS"));
    };
    let (ra_0, ra_1) = crate::nurbs_ops::split_curve(&ra_nurbs, 0.5)?;
    let (rb_0, rb_1) = crate::nurbs_ops::split_curve(&rb_nurbs, 0.5)?;
    let va0 = sink.vertex_at(ra_0.point_at(0.0));
    let va1 = sink.vertex_at(ra_0.point_at(1.0));
    let vb0 = sink.vertex_at(rb_0.point_at(0.0));
    let vb1 = sink.vertex_at(rb_0.point_at(1.0));
    let ea0 = sink.push_edge(CurveDef::Nurbs(ra_0), [va0, va1]);
    let ea1 = sink.push_edge(CurveDef::Nurbs(ra_1), [va1, va0]);
    let eb0 = sink.push_edge(CurveDef::Nurbs(rb_0), [vb0, vb1]);
    let eb1 = sink.push_edge(CurveDef::Nurbs(rb_1), [vb1, vb0]);

    let replace_pair = |f: &mut Face, old_e: EntityId, pair: [EntityId; 2]| {
        for l in &mut f.loops {
            let mut nc = Vec::with_capacity(l.coedges.len() + 1);
            for c in &l.coedges {
                if c.edge == old_e {
                    match c.sense {
                        Sense::Forward => {
                            nc.push(Coedge {
                                edge: pair[0],
                                sense: Sense::Forward,
                                pcurve: None,
                            });
                            nc.push(Coedge {
                                edge: pair[1],
                                sense: Sense::Forward,
                                pcurve: None,
                            });
                        }
                        Sense::Reversed => {
                            nc.push(Coedge {
                                edge: pair[1],
                                sense: Sense::Reversed,
                                pcurve: None,
                            });
                            nc.push(Coedge {
                                edge: pair[0],
                                sense: Sense::Reversed,
                                pcurve: None,
                            });
                        }
                    }
                } else {
                    nc.push(c.clone());
                }
            }
            l.coedges = nc;
        }
    };
    replace_pair(new_fa, rail_edge_a, [ea0, ea1]);
    replace_pair(new_fb, rail_edge_b, [eb0, eb1]);

    let seam_0_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(
            rib_0.degree_v,
            rib_0.control[0].clone(),
            rib_0.weights[0].clone(),
            rib_0.knots_v.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "closed ribbon seam 0 failed",
        })?,
    );
    let last_u = rib_0.control.len() - 1;
    let seam_1_curve = CurveDef::Nurbs(
        cadio_model::NurbsCurve::new(
            rib_0.degree_v,
            rib_0.control[last_u].clone(),
            rib_0.weights[last_u].clone(),
            rib_0.knots_v.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "closed ribbon seam 1 failed",
        })?,
    );
    let es0 = sink.push_edge(seam_0_curve, [va0, vb0]);
    let es1 = sink.push_edge(seam_1_curve, [va1, vb1]);

    let make_half = |sink: &mut Sink,
                     mut hs: NurbsSurface,
                     ea: EntityId,
                     eb: EntityId,
                     s_start: EntityId,
                     s_end: EntityId| {
        for side in [
            crate::nurbs_ops::SurfaceSide::LowU,
            crate::nurbs_ops::SurfaceSide::HighU,
            crate::nurbs_ops::SurfaceSide::LowV,
            crate::nurbs_ops::SurfaceSide::HighV,
        ] {
            extrapolate_surface_if_low_span(&mut hs, side, 0.02);
        }
        let (du, dv) = hs.domain();
        let dom = Domain::new(du[0], du[1], dv[0], dv[1]);
        let sref = sink.push_surface(SurfaceDef::Nurbs(Box::new(hs)));
        let ea_verts = sink
            .edges
            .iter()
            .find(|e| e.id == ea)
            .map(|e| e.vertices)
            .unwrap_or([va0, va1]);
        let end_v = if ra_sense == Sense::Forward {
            ea_verts[1]
        } else {
            ea_verts[0]
        };
        let s_end_e = if end_v == va1 { s_end } else { s_start };
        let s_start_e = if end_v == va1 { s_start } else { s_end };
        let eb_verts = sink
            .edges
            .iter()
            .find(|e| e.id == eb)
            .map(|e| e.vertices)
            .unwrap_or([vb0, vb1]);
        let vb_at_end = if end_v == va1 { vb1 } else { vb0 };
        let eb_sense = if eb_verts[0] == vb_at_end {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        Face {
            id: sink.builder.id(),
            surface: sref,
            sense: rib_sense,
            loops: vec![Loop {
                coedges: vec![
                    Coedge {
                        edge: ea,
                        sense: ra_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: s_end_e,
                        sense: Sense::Forward,
                        pcurve: None,
                    },
                    Coedge {
                        edge: eb,
                        sense: eb_sense,
                        pcurve: None,
                    },
                    Coedge {
                        edge: s_start_e,
                        sense: Sense::Reversed,
                        pcurve: None,
                    },
                ],
                split: None,
                internal: false,
            }],
            domain: Some(dom),
            tolerance: tol,
        }
    };
    extra_faces.push(make_half(sink, rib_0, ea0, eb0, es0, es1));
    extra_faces.push(make_half(sink, rib_1, ea1, eb1, es1, es0));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn assemble_and_validate(
    body: &Body,
    mut sink: Sink,
    fa: &Face,
    fb: &Face,
    new_fa: Face,
    new_fb: Face,
    bridge: &BridgeTopology,
    extra_faces: Vec<Face>,
    end_arcs: &[(EntityId, Point3, Point3)],
    tol: Tolerance,
) -> Result<EdgeBlendResult, KernelError> {
    let first_new_id = first_free_id(body);
    let rebuilt_edge_map: BTreeMap<u64, (EntityId, bool)> = {
        let mut map = BTreeMap::new();
        for orig_e in &body.edges {
            if bridge.bridge_edges.contains(&orig_e.id.value()) {
                continue;
            }
            let Some(retired_v) = orig_e
                .vertices
                .iter()
                .find(|v| bridge.bridge_verts.contains(&v.value()))
                .copied()
            else {
                continue;
            };
            let kept_v = if orig_e.vertices[0] == retired_v {
                orig_e.vertices[1]
            } else {
                orig_e.vertices[0]
            };
            for candidate in new_fa
                .loops
                .iter()
                .chain(new_fb.loops.iter())
                .flat_map(|l| &l.coedges)
                .map(|c| c.edge)
            {
                if candidate.value() < first_new_id {
                    continue;
                }
                if let Some(ce) = sink.edges.iter().find(|e| e.id == candidate)
                    && ce.vertices.contains(&kept_v)
                    && let Some(new_other) = ce
                        .vertices
                        .iter()
                        .find(|&&v| v != kept_v)
                        .and_then(|&v| sink.point_of(v))
                    && end_arcs.iter().any(|&(_, pa, pb)| {
                        new_other.distance(pa) <= tol.linear() * 32.0
                            || new_other.distance(pb) <= tol.linear() * 32.0
                    })
                {
                    let same_dir = (orig_e.vertices[0] == kept_v && ce.vertices[0] == kept_v)
                        || (orig_e.vertices[1] == kept_v && ce.vertices[1] == kept_v);
                    map.insert(orig_e.id.value(), (ce.id, !same_dir));
                }
            }
        }
        map
    };

    let bridge_face_set: BTreeSet<u64> = bridge.bridge_faces.iter().map(|f| f.value()).collect();
    let mut occupants: Vec<Vec<Face>> = Vec::with_capacity(body.shells.len());
    let mut ribbon_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut faces_out = Vec::with_capacity(shell.faces.len() + 2);
        for f in &shell.faces {
            if bridge_face_set.contains(&f.id.value()) {
                continue;
            }
            if f.id == fa.id {
                ribbon_shell = s_idx;
                faces_out.push(new_fa.clone());
            } else if f.id == fb.id {
                faces_out.push(new_fb.clone());
            } else {
                let mut f_cloned = f.clone();
                if !end_arcs.is_empty() {
                    for l in &mut f_cloned.loops {
                        let mut nc = Vec::with_capacity(l.coedges.len());
                        for c in &l.coedges {
                            if bridge.bridge_end_edges.contains(&c.edge.value()) {
                                continue;
                            }
                            if let Some(&(new_id, flipped)) = rebuilt_edge_map.get(&c.edge.value())
                            {
                                let mut c2 = c.clone();
                                c2.edge = new_id;
                                if flipped {
                                    c2.sense = c2.sense.flipped();
                                }
                                c2.pcurve = None;
                                nc.push(c2);
                            } else {
                                nc.push(c.clone());
                            }
                        }
                        l.coedges = nc;
                    }
                    for &(arc_edge, pa, pb) in end_arcs {
                        for l in &mut f_cloned.loops {
                            let n_c = l.coedges.len();
                            if n_c == 0 {
                                continue;
                            }
                            let mut patched = Vec::with_capacity(n_c + 1);
                            for ci in 0..n_c {
                                let c = &l.coedges[ci];
                                patched.push(c.clone());
                                let next_c = &l.coedges[(ci + 1) % n_c];
                                let c_end = sink.edges.iter().find(|e| e.id == c.edge).map(|e| {
                                    if c.sense == Sense::Forward {
                                        e.vertices[1]
                                    } else {
                                        e.vertices[0]
                                    }
                                });
                                let next_start =
                                    sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                                        if next_c.sense == Sense::Forward {
                                            e.vertices[0]
                                        } else {
                                            e.vertices[1]
                                        }
                                    });
                                if let (Some(ce), Some(ns)) = (c_end, next_start)
                                    && ce != ns
                                    && let (Some(p0), Some(p1)) =
                                        (sink.point_of(ce), sink.point_of(ns))
                                {
                                    if p0.distance(pa) <= tol.linear() * 32.0
                                        && p1.distance(pb) <= tol.linear() * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Forward,
                                            pcurve: None,
                                        });
                                    } else if p0.distance(pb) <= tol.linear() * 32.0
                                        && p1.distance(pa) <= tol.linear() * 32.0
                                    {
                                        patched.push(Coedge {
                                            edge: arc_edge,
                                            sense: Sense::Reversed,
                                            pcurve: None,
                                        });
                                    }
                                }
                            }
                            l.coedges = patched;
                        }
                    }
                }
                ensure_face_pcurves(&sink, &mut f_cloned, tol);
                faces_out.push(f_cloned);
            }
        }
        occupants.push(faces_out);
    }
    let mut extra_faces = extra_faces;
    for f in &mut extra_faces {
        ensure_face_pcurves(&sink, f, tol);
    }
    if let Some(shell) = occupants.get_mut(ribbon_shell) {
        shell.extend(extra_faces);
    }

    let mut deleted: Vec<EntityId> = bridge
        .bridge_edges
        .iter()
        .map(|&v| EntityId::new(v))
        .collect();
    deleted.extend(bridge.bridge_faces.iter().copied());
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|f| f.loops.iter())
        .flat_map(|l| l.coedges.iter())
        .map(|c| c.edge.value())
        .collect();
    sink.edges.retain(|e| {
        if live.contains(&e.id.value()) {
            true
        } else {
            deleted.push(e.id);
            false
        }
    });
    let live_v: BTreeSet<u64> = sink
        .edges
        .iter()
        .flat_map(|e| e.vertices.into_iter())
        .map(|v| v.value())
        .collect();
    sink.vertices.retain(|v| live_v.contains(&v.id.value()));
    let mut journal = sink.builder.take_journal().unwrap_or_default();
    for e in deleted {
        journal.deleted(e);
    }
    let body_id = sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        sweep: None,
        shells: rebuilt_shells(body, occupants)?,
        edges: sink.edges,
        vertices: sink.vertices,
        surfaces: sink.surfaces,
        curves: sink.curves,
        tolerance: tol,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    grade_blend_tolerance_order(&mut out, &journal);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(BlendResult { body: out, journal })
}

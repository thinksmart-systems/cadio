//! Exact 3D folded sheet metal B-Rep construction and non-developable body validation.
//!
//! Builds a closed manifold solid directly from [`ResolvedSheetMetal`] with exact `SurfaceDef::Plane`
//! flange faces, exact `SurfaceDef::Cylinder` inner (`R_i`) and outer (`R_i + t`) bend fillets,
//! exact corner relief walls, populated pcurves, and full [`crate::validate::validate`] closure.

use std::collections::BTreeMap;

use cadio_model::sheet_metal::{BendDirection, SheetMetalModel};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Turn, Vector3, Vertex,
};

use crate::capability::Capability;
use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

use super::relief::{
    BoundaryEdge, ResolvedBend, ResolvedFlange, ResolvedSheetMetal, resolve_sheet_metal,
};

#[derive(Clone, Copy, Debug)]
struct PortalTopology {
    /// Bottom edge running `p0 -> p1` (parent bottom uses Forward).
    bot_edge: EntityId,
    /// Top edge running `p0 -> p1` (parent top uses Reversed).
    top_edge: EntityId,
    /// Vertical seam at `p0` running `bot -> top` (parent arriving side uses Reversed).
    seam_0: EntityId,
    /// Vertical seam at `p1` running `bot -> top` (parent leaving side uses Forward).
    seam_1: EntityId,
    bot_v0: EntityId,
    bot_v1: EntityId,
    top_v0: EntityId,
    top_v1: EntityId,
}

/// Build the exact closed manifold 3D folded B-Rep [`Body`] for `model`.
///
/// Validates both 3D non-self-intersection across flanges and 2D flat-pattern non-self-intersection,
/// populates exact pcurves, and verifies [`crate::validate::validate`] before returning.
pub fn build_sheet_metal_body(
    model: &SheetMetalModel,
    _tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let resolved = resolve_sheet_metal(model)?;
    check_3d_flange_collisions(&resolved)?;
    // Refuse models whose unfolded flat pattern self-intersects.
    let _ = super::unfold::unfold_resolved(&resolved, model)?;

    let body = stitch_sheet_metal_brep(&resolved)?;
    crate::validate::validate(&body)
        .map_err(|err| KernelError::InvalidTopology { check: err.check() })?;
    Ok(body)
}

/// Validate whether an arbitrary B-Rep [`Body`] lies inside the constant-thickness developable
/// planar/cylindrical sheet metal closure, refusing spheres, tori, cones, doubly curved NURBS
/// patches, and variable-thickness solids with descriptive [`KernelError::Unsupported`] reasons.
pub fn validate_sheet_metal_body(body: &Body) -> Result<(), KernelError> {
    if body.kind != BodyKind::Solid || body.face_count() == 0 {
        return Err(KernelError::unsupported(
            Capability::Thickness,
            "sheet metal unfolding requires a closed manifold solid body",
        ));
    }

    let mut planes: Vec<(Vector3, f64)> = Vec::new();
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(surface) = body.surface(face.surface) else {
                continue;
            };
            match surface {
                SurfaceDef::Plane { origin, normal } => {
                    let n = if face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    };
                    if let Some(unit) = n.normalized() {
                        let d = Vector3::from(*origin).dot(unit);
                        planes.push((unit, d));
                    }
                }
                SurfaceDef::Cylinder { .. } => {}
                SurfaceDef::Sphere { .. } => {
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "non-developable spherical surface cannot be unfolded as sheet metal",
                    ));
                }
                SurfaceDef::Torus { .. } => {
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "non-developable toroidal surface cannot be unfolded as sheet metal",
                    ));
                }
                SurfaceDef::Cone { .. } => {
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "conical surface is outside the planar/cylindrical sheet metal MVP closure",
                    ));
                }
                SurfaceDef::Nurbs(patch) => {
                    let ([u0, u1], [v0, v1]) = patch.domain();
                    let mut doubly_curved = false;
                    for iu in 1..=3 {
                        for iv in 1..=3 {
                            let u = u0 + (u1 - u0) * (iu as f64 / 4.0);
                            let v = v0 + (v1 - v0) * (iv as f64 / 4.0);
                            let curv = surface.curvature(u, v);
                            if curv.gaussian.is_finite() && curv.gaussian.abs() > 1e-6 {
                                doubly_curved = true;
                            }
                        }
                    }
                    if doubly_curved {
                        return Err(KernelError::unsupported(
                            Capability::Thickness,
                            "non-developable doubly curved free-form NURBS surface (non-zero Gaussian curvature) cannot be unfolded as sheet metal",
                        ));
                    }
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "free-form NURBS surface is outside the sheet metal MVP closure",
                    ));
                }
                SurfaceDef::Revolution { .. } => {
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "non-developable surface of revolution cannot be unfolded as sheet metal",
                    ));
                }
                SurfaceDef::Extrusion { .. } | SurfaceDef::Offset { .. } => {
                    return Err(KernelError::unsupported(
                        Capability::Thickness,
                        "general swept or offset surface is outside the sheet metal MVP closure",
                    ));
                }
            }
        }
    }

    // Check constant wall thickness across opposing parallel planar face pairs when a solid has
    // stepped/variable thickness (more than one distinct small opposing plane separation along the
    // same normal direction).
    let mut thickness_samples_by_dir: Vec<(Vector3, Vec<f64>)> = Vec::new();
    for i in 0..planes.len() {
        for j in (i + 1)..planes.len() {
            let (ni, di) = planes[i];
            let (nj, dj) = planes[j];
            if ni.dot(nj) < -0.9999 {
                let dist = (di + dj).abs();
                if dist > 1e-5 {
                    let canonical = canonical_dir(ni);
                    if let Some((_, list)) = thickness_samples_by_dir
                        .iter_mut()
                        .find(|(d, _)| d.dot(canonical).abs() > 0.999)
                    {
                        if !list.iter().any(|&v| (v - dist).abs() <= 1e-3) {
                            list.push(dist);
                        }
                    } else {
                        thickness_samples_by_dir.push((canonical, vec![dist]));
                    }
                }
            }
        }
    }
    for (_, mut dists) in thickness_samples_by_dir {
        dists.sort_by(f64::total_cmp);
        if dists.len() >= 2 && dists[0] < dists[1] * 0.99 && dists[1] < dists[0] * 4.0 {
            return Err(KernelError::unsupported(
                Capability::Thickness,
                format!(
                    "variable-thickness solid ({:.3} mm vs {:.3} mm) cannot be unfolded as constant-thickness sheet metal",
                    dists[0], dists[1]
                ),
            ));
        }
    }

    Ok(())
}

fn canonical_dir(v: Vector3) -> Vector3 {
    if v.z < -1e-9
        || (v.z.abs() <= 1e-9 && v.y < -1e-9)
        || (v.z.abs() <= 1e-9 && v.y.abs() <= 1e-9 && v.x < 0.0)
    {
        v * -1.0
    } else {
        v
    }
}

/// Stitch every planar flange and cylindrical bend strip into a single closed manifold [`Body`].
fn stitch_sheet_metal_brep(resolved: &ResolvedSheetMetal) -> Result<Body, KernelError> {
    let scale = estimate_body_scale(resolved);
    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(0),
        sweep: None,
        shells: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance: Tolerance::for_scale(2.0 * scale),
    };
    body.id = builder.id();

    let mut faces: Vec<Face> = Vec::new();
    // Portal edges arriving at each child flange (populated when its parent bend is built).
    let mut child_entry_portals: BTreeMap<String, PortalTopology> = BTreeMap::new();

    for flange_id in &resolved.flange_order {
        let flange = &resolved.flanges[flange_id];
        let entry_portal = child_entry_portals.get(flange_id).copied();
        let exit_portals = emit_flange_faces(
            &mut builder,
            &mut body,
            &mut faces,
            flange,
            resolved.thickness_mm,
            entry_portal,
        )?;

        // For each outgoing bend portal leaving this flange, build the cylindrical bend strip
        // and record its exit portal for the child flange.
        for (bend_id, parent_portal) in exit_portals {
            let bend = &resolved.bends[&bend_id];
            let child_flange = &resolved.flanges[&bend.child_flange];
            let child_portal = emit_bend_strip_faces(
                &mut builder,
                &mut body,
                &mut faces,
                flange,
                child_flange,
                bend,
                parent_portal,
                resolved.thickness_mm,
            );
            child_entry_portals.insert(bend.child_flange.clone(), child_portal);
        }
    }

    body.shells.push(Shell::new(faces));
    crate::pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// Emit top, bottom, and free lateral faces for one flange, returning its outgoing bend portals.
fn emit_flange_faces(
    builder: &mut Builder,
    body: &mut Body,
    faces: &mut Vec<Face>,
    flange: &ResolvedFlange,
    thickness_mm: f64,
    entry_portal: Option<PortalTopology>,
) -> Result<Vec<(String, PortalTopology)>, KernelError> {
    let n = flange.boundary.len();
    let frame = &flange.frame_3d;
    let entry_idx = flange
        .boundary
        .iter()
        .position(|e| matches!(e, BoundaryEdge::BendEntry { .. }));

    // Allocate vertex IDs along outer loop, reusing exact entry portal vertices when present.
    let mut bot_v = vec![EntityId::new(0); n];
    let mut top_v = vec![EntityId::new(0); n];
    if let (Some(ei), Some(ep)) = (entry_idx, entry_portal) {
        let next = (ei + 1) % n;
        // BendEntry runs p1 -> p0 in child's CCW loop, so start is v1 and end is v0!
        bot_v[ei] = ep.bot_v1;
        top_v[ei] = ep.top_v1;
        bot_v[next] = ep.bot_v0;
        top_v[next] = ep.top_v0;
    }
    for i in 0..n {
        if bot_v[i].value() == 0 {
            let p = flange.boundary[i].start();
            bot_v[i] = add_vertex(builder, body, frame.point_at(p.x, p.y, 0.0));
        }
        if top_v[i].value() == 0 {
            let p = flange.boundary[i].start();
            top_v[i] = add_vertex(builder, body, frame.point_at(p.x, p.y, thickness_mm));
        }
    }

    // Allocate vertical seams, reusing exact entry portal seams when present.
    let mut seams = vec![EntityId::new(0); n];
    if let (Some(ei), Some(ep)) = (entry_idx, entry_portal) {
        let next = (ei + 1) % n;
        seams[ei] = ep.seam_1;
        seams[next] = ep.seam_0;
    }
    for i in 0..n {
        if seams[i].value() == 0 {
            let p = flange.boundary[i].start();
            let a = frame.point_at(p.x, p.y, 0.0);
            let b = frame.point_at(p.x, p.y, thickness_mm);
            seams[i] = add_edge(builder, body, CurveDef::line(a, b), [bot_v[i], top_v[i]]);
        }
    }

    // Allocate bottom & top boundary edges + track orientation in the flange's CCW loop.
    let mut bot_coedges: Vec<(EntityId, Sense)> = Vec::with_capacity(n);
    let mut top_coedges_ccw: Vec<(EntityId, Sense)> = Vec::with_capacity(n);
    let mut exit_portals: Vec<(String, PortalTopology)> = Vec::new();
    let mut outline_pts: Vec<Point2> = Vec::with_capacity(n * 2);

    for (i, seg) in flange.boundary.iter().enumerate() {
        let next = (i + 1) % n;
        outline_pts.push(seg.start());

        match seg {
            BoundaryEdge::BendEntry { .. } => {
                let ep = entry_portal.ok_or(KernelError::InvalidTopology {
                    check: "missing entry bend portal",
                })?;
                // ep.bot_edge runs c_bot_0 -> c_bot_1; child CCW loop runs c_1 -> c_0 => Reversed!
                bot_coedges.push((ep.bot_edge, Sense::Reversed));
                top_coedges_ccw.push((ep.top_edge, Sense::Reversed));
            }
            BoundaryEdge::BendExit { bend_id, from, to } => {
                let b_edge = add_edge(
                    builder,
                    body,
                    CurveDef::line(
                        frame.point_at(from.x, from.y, 0.0),
                        frame.point_at(to.x, to.y, 0.0),
                    ),
                    [bot_v[i], bot_v[next]],
                );
                let t_edge = add_edge(
                    builder,
                    body,
                    CurveDef::line(
                        frame.point_at(from.x, from.y, thickness_mm),
                        frame.point_at(to.x, to.y, thickness_mm),
                    ),
                    [top_v[i], top_v[next]],
                );
                bot_coedges.push((b_edge, Sense::Forward));
                top_coedges_ccw.push((t_edge, Sense::Forward));
                exit_portals.push((
                    bend_id.clone(),
                    PortalTopology {
                        bot_edge: b_edge,
                        top_edge: t_edge,
                        seam_0: seams[i],
                        seam_1: seams[next],
                        bot_v0: bot_v[i],
                        bot_v1: bot_v[next],
                        top_v0: top_v[i],
                        top_v1: top_v[next],
                    },
                ));
            }
            BoundaryEdge::FreeLine { from, to } => {
                let b_edge = add_edge(
                    builder,
                    body,
                    CurveDef::line(
                        frame.point_at(from.x, from.y, 0.0),
                        frame.point_at(to.x, to.y, 0.0),
                    ),
                    [bot_v[i], bot_v[next]],
                );
                let t_edge = add_edge(
                    builder,
                    body,
                    CurveDef::line(
                        frame.point_at(from.x, from.y, thickness_mm),
                        frame.point_at(to.x, to.y, thickness_mm),
                    ),
                    [top_v[i], top_v[next]],
                );
                bot_coedges.push((b_edge, Sense::Forward));
                top_coedges_ccw.push((t_edge, Sense::Forward));

                let outward = frame
                    .dir_at(to.y - from.y, -(to.x - from.x))
                    .normalized()
                    .unwrap_or(frame.x_axis);
                let surface = SurfaceDef::plane(frame.point_at(from.x, from.y, 0.0), outward);
                let corners = [
                    frame.point_at(from.x, from.y, 0.0),
                    frame.point_at(to.x, to.y, 0.0),
                    frame.point_at(to.x, to.y, thickness_mm),
                    frame.point_at(from.x, from.y, thickness_mm),
                ];
                let domain = plane_domain(&surface, &corners);
                faces.push(make_face(
                    builder,
                    body,
                    surface,
                    domain,
                    Sense::Forward,
                    vec![vec![
                        (seams[i], Sense::Forward),
                        (t_edge, Sense::Forward),
                        (seams[next], Sense::Reversed),
                        (b_edge, Sense::Reversed),
                    ]],
                ));
            }
            BoundaryEdge::FreeArc {
                centre,
                radius,
                from,
                to,
                turn,
            } => {
                let ccw = matches!(turn, Turn::Ccw);
                let b_curve = CurveDef::arc_between(
                    frame.point_at(centre.x, centre.y, 0.0),
                    frame.normal,
                    *radius,
                    frame.point_at(from.x, from.y, 0.0),
                    frame.point_at(to.x, to.y, 0.0),
                    ccw,
                );
                let t_curve = CurveDef::arc_between(
                    frame.point_at(centre.x, centre.y, thickness_mm),
                    frame.normal,
                    *radius,
                    frame.point_at(from.x, from.y, thickness_mm),
                    frame.point_at(to.x, to.y, thickness_mm),
                    ccw,
                );
                let b_edge = add_edge(builder, body, b_curve, [bot_v[i], bot_v[next]]);
                let t_edge = add_edge(builder, body, t_curve, [top_v[i], top_v[next]]);
                bot_coedges.push((b_edge, Sense::Forward));
                top_coedges_ccw.push((t_edge, Sense::Forward));

                let surface = SurfaceDef::cylinder(
                    frame.point_at(centre.x, centre.y, 0.0),
                    frame.normal,
                    *radius,
                );
                let domain = cyl_domain(
                    &surface,
                    frame.point_at(from.x, from.y, 0.0),
                    frame.point_at(to.x, to.y, 0.0),
                    ccw,
                    0.0,
                    thickness_mm,
                );
                let face_sense = if ccw { Sense::Forward } else { Sense::Reversed };
                faces.push(make_face(
                    builder,
                    body,
                    surface,
                    Some(domain),
                    face_sense,
                    vec![vec![
                        (seams[i], Sense::Forward),
                        (t_edge, Sense::Forward),
                        (seams[next], Sense::Reversed),
                        (b_edge, Sense::Reversed),
                    ]],
                ));
            }
        }
    }

    // Build top & bottom loops (plus any CW interior holes).
    let mut bottom_loops = vec![bot_coedges];
    let mut top_loops = vec![
        top_coedges_ccw
            .into_iter()
            .rev()
            .map(|(eid, s)| (eid, s.flipped()))
            .collect::<Vec<_>>(),
    ];

    for hole in &flange.holes {
        let hn = hole.len();
        if hn < 3 {
            continue;
        }
        let mut h_bot_v = Vec::with_capacity(hn);
        let mut h_top_v = Vec::with_capacity(hn);
        for &p in hole {
            outline_pts.push(p);
            h_bot_v.push(add_vertex(builder, body, frame.point_at(p.x, p.y, 0.0)));
            h_top_v.push(add_vertex(
                builder,
                body,
                frame.point_at(p.x, p.y, thickness_mm),
            ));
        }
        let mut h_seams = Vec::with_capacity(hn);
        let mut h_bot_edges = Vec::with_capacity(hn);
        let mut h_top_edges = Vec::with_capacity(hn);
        for i in 0..hn {
            let next = (i + 1) % hn;
            let p0 = hole[i];
            let p1 = hole[next];
            h_seams.push(add_edge(
                builder,
                body,
                CurveDef::line(
                    frame.point_at(p0.x, p0.y, 0.0),
                    frame.point_at(p0.x, p0.y, thickness_mm),
                ),
                [h_bot_v[i], h_top_v[i]],
            ));
            h_bot_edges.push(add_edge(
                builder,
                body,
                CurveDef::line(
                    frame.point_at(p0.x, p0.y, 0.0),
                    frame.point_at(p1.x, p1.y, 0.0),
                ),
                [h_bot_v[i], h_bot_v[next]],
            ));
            h_top_edges.push(add_edge(
                builder,
                body,
                CurveDef::line(
                    frame.point_at(p0.x, p0.y, thickness_mm),
                    frame.point_at(p1.x, p1.y, thickness_mm),
                ),
                [h_top_v[i], h_top_v[next]],
            ));
        }
        for i in 0..hn {
            let next = (i + 1) % hn;
            let p0 = hole[i];
            let p1 = hole[next];
            let outward = frame
                .dir_at(p1.y - p0.y, -(p1.x - p0.x))
                .normalized()
                .unwrap_or(frame.x_axis);
            let surface = SurfaceDef::plane(frame.point_at(p0.x, p0.y, 0.0), outward);
            let corners = [
                frame.point_at(p0.x, p0.y, 0.0),
                frame.point_at(p1.x, p1.y, 0.0),
                frame.point_at(p1.x, p1.y, thickness_mm),
                frame.point_at(p0.x, p0.y, thickness_mm),
            ];
            let domain = plane_domain(&surface, &corners);
            faces.push(make_face(
                builder,
                body,
                surface,
                domain,
                Sense::Forward,
                vec![vec![
                    (h_seams[i], Sense::Forward),
                    (h_top_edges[i], Sense::Forward),
                    (h_seams[next], Sense::Reversed),
                    (h_bot_edges[i], Sense::Reversed),
                ]],
            ));
        }
        bottom_loops.push(h_bot_edges.iter().map(|&e| (e, Sense::Forward)).collect());
        top_loops.push(
            h_top_edges
                .iter()
                .rev()
                .map(|&e| (e, Sense::Reversed))
                .collect(),
        );
    }

    let bot_surface = SurfaceDef::plane(frame.point_at(0.0, 0.0, 0.0), frame.normal * -1.0);
    let top_surface = SurfaceDef::plane(frame.point_at(0.0, 0.0, thickness_mm), frame.normal);
    let bot_pts: Vec<Point3> = outline_pts
        .iter()
        .map(|p| frame.point_at(p.x, p.y, 0.0))
        .collect();
    let top_pts: Vec<Point3> = outline_pts
        .iter()
        .map(|p| frame.point_at(p.x, p.y, thickness_mm))
        .collect();
    let bot_domain = plane_domain(&bot_surface, &bot_pts);
    let top_domain = plane_domain(&top_surface, &top_pts);

    faces.push(make_face(
        builder,
        body,
        bot_surface,
        bot_domain,
        Sense::Forward,
        bottom_loops,
    ));
    faces.push(make_face(
        builder,
        body,
        top_surface,
        top_domain,
        Sense::Forward,
        top_loops,
    ));

    Ok(exit_portals)
}

/// Emit the cylindrical bend strip faces (inner `R_i`, outer `R_i + t`, and 2 planar side sectors)
/// connecting `parent_portal` to the child flange's entry portal.
#[allow(clippy::too_many_arguments)]
fn emit_bend_strip_faces(
    builder: &mut Builder,
    body: &mut Body,
    faces: &mut Vec<Face>,
    parent: &ResolvedFlange,
    child: &ResolvedFlange,
    bend: &ResolvedBend,
    p_portal: PortalTopology,
    thickness_mm: f64,
) -> PortalTopology {
    let p_frame = &parent.frame_3d;
    let c_frame = &child.frame_3d;
    let p0 = bend.parent_p0;
    let p1 = bend.parent_p1;
    let width = p0.distance(p1);
    let e_dir = p_frame
        .dir_at(p1.x - p0.x, p1.y - p0.y)
        .normalized()
        .unwrap_or(p_frame.y_axis);
    let r_i = bend.metrics.inside_radius_mm;
    let r_o = bend.metrics.outside_radius_mm;
    let sharp_inner = r_i <= 1e-9;

    // Bend cylinder axis passes through `center_0` (at p0) and `center_1` (at p1) along `e_dir`.
    let p0_bot = p_frame.point_at(p0.x, p0.y, 0.0);
    let p1_bot = p_frame.point_at(p1.x, p1.y, 0.0);
    let p0_top = p_frame.point_at(p0.x, p0.y, thickness_mm);
    let p1_top = p_frame.point_at(p1.x, p1.y, thickness_mm);

    let (center_0, center_1, arc_ccw) = match bend.direction {
        BendDirection::Up => (
            p0_bot + p_frame.normal * (thickness_mm + r_i),
            p1_bot + p_frame.normal * (thickness_mm + r_i),
            false,
        ),
        BendDirection::Down => (
            p0_bot + p_frame.normal * (-r_i),
            p1_bot + p_frame.normal * (-r_i),
            true,
        ),
    };

    // Child portal 3D coordinates (child local u = 0, v in {0, width}).
    let c0_bot = c_frame.point_at(0.0, 0.0, 0.0);
    let c1_bot = c_frame.point_at(0.0, width, 0.0);
    let c0_top = c_frame.point_at(0.0, 0.0, thickness_mm);
    let c1_top = c_frame.point_at(0.0, width, thickness_mm);

    // Allocate child portal vertices & straight edges, sharing the inner crease directly when R_i == 0.
    let (c_bot_v0, c_bot_v1, c_bot_edge) = if sharp_inner && bend.direction == BendDirection::Down {
        (p_portal.bot_v0, p_portal.bot_v1, p_portal.bot_edge)
    } else {
        let v0 = add_vertex(builder, body, c0_bot);
        let v1 = add_vertex(builder, body, c1_bot);
        let e = add_edge(builder, body, CurveDef::line(c0_bot, c1_bot), [v0, v1]);
        (v0, v1, e)
    };

    let (c_top_v0, c_top_v1, c_top_edge) = if sharp_inner && bend.direction == BendDirection::Up {
        (p_portal.top_v0, p_portal.top_v1, p_portal.top_edge)
    } else {
        let v0 = add_vertex(builder, body, c0_top);
        let v1 = add_vertex(builder, body, c1_top);
        let e = add_edge(builder, body, CurveDef::line(c0_top, c1_top), [v0, v1]);
        (v0, v1, e)
    };

    let c_seam_0 = add_edge(
        builder,
        body,
        CurveDef::line(c0_bot, c0_top),
        [c_bot_v0, c_top_v0],
    );
    let c_seam_1 = add_edge(
        builder,
        body,
        CurveDef::line(c1_bot, c1_top),
        [c_bot_v1, c_top_v1],
    );

    // Bottom cylindrical wall (radius R_o Forward if Up; radius R_i Reversed if Down & R_i > 0).
    let bot_arcs = if sharp_inner && bend.direction == BendDirection::Down {
        None
    } else {
        let radius = match bend.direction {
            BendDirection::Up => r_o,
            BendDirection::Down => r_i,
        };
        let sense = match bend.direction {
            BendDirection::Up => Sense::Forward,
            BendDirection::Down => Sense::Reversed,
        };
        let a0 = add_edge(
            builder,
            body,
            CurveDef::arc_between(center_0, e_dir, radius, p0_bot, c0_bot, arc_ccw),
            [p_portal.bot_v0, c_bot_v0],
        );
        let a1 = add_edge(
            builder,
            body,
            CurveDef::arc_between(center_1, e_dir, radius, p1_bot, c1_bot, arc_ccw),
            [p_portal.bot_v1, c_bot_v1],
        );
        let cyl = SurfaceDef::cylinder(center_0, e_dir, radius);
        let dom = cyl_domain(&cyl, p0_bot, c0_bot, arc_ccw, 0.0, width);
        faces.push(make_face(
            builder,
            body,
            cyl,
            Some(dom),
            sense,
            vec![vec![
                (p_portal.bot_edge, Sense::Reversed),
                (a0, Sense::Forward),
                (c_bot_edge, Sense::Forward),
                (a1, Sense::Reversed),
            ]],
        ));
        Some((a0, a1))
    };

    // Top cylindrical wall (radius R_i Reversed if Up & R_i > 0; radius R_o Forward if Down).
    let top_arcs = if sharp_inner && bend.direction == BendDirection::Up {
        None
    } else {
        let radius = match bend.direction {
            BendDirection::Up => r_i,
            BendDirection::Down => r_o,
        };
        let sense = match bend.direction {
            BendDirection::Up => Sense::Reversed,
            BendDirection::Down => Sense::Forward,
        };
        let a0 = add_edge(
            builder,
            body,
            CurveDef::arc_between(center_0, e_dir, radius, p0_top, c0_top, arc_ccw),
            [p_portal.top_v0, c_top_v0],
        );
        let a1 = add_edge(
            builder,
            body,
            CurveDef::arc_between(center_1, e_dir, radius, p1_top, c1_top, arc_ccw),
            [p_portal.top_v1, c_top_v1],
        );
        let cyl = SurfaceDef::cylinder(center_0, e_dir, radius);
        let dom = cyl_domain(&cyl, p0_top, c0_top, arc_ccw, 0.0, width);
        faces.push(make_face(
            builder,
            body,
            cyl,
            Some(dom),
            sense,
            vec![vec![
                (p_portal.top_edge, Sense::Forward),
                (a1, Sense::Forward),
                (c_top_edge, Sense::Reversed),
                (a0, Sense::Reversed),
            ]],
        ));
        Some((a0, a1))
    };

    // Start side planar annular sector (at p0, outward normal -e_dir).
    let mut side0_loop = vec![(p_portal.seam_0, Sense::Forward)];
    if let Some((ta0, _)) = top_arcs {
        side0_loop.push((ta0, Sense::Forward));
    }
    side0_loop.push((c_seam_0, Sense::Reversed));
    if let Some((ba0, _)) = bot_arcs {
        side0_loop.push((ba0, Sense::Reversed));
    }
    let side0_surf = SurfaceDef::plane(p0_bot, e_dir * -1.0);
    let side0_dom = plane_domain(&side0_surf, &[p0_bot, p0_top, c0_bot, c0_top, center_0]);
    faces.push(make_face(
        builder,
        body,
        side0_surf,
        side0_dom,
        Sense::Forward,
        vec![side0_loop],
    ));

    // End side planar annular sector (at p1, outward normal +e_dir).
    let mut side1_loop = vec![(p_portal.seam_1, Sense::Reversed)];
    if let Some((_, ba1)) = bot_arcs {
        side1_loop.push((ba1, Sense::Forward));
    }
    side1_loop.push((c_seam_1, Sense::Forward));
    if let Some((_, ta1)) = top_arcs {
        side1_loop.push((ta1, Sense::Reversed));
    }
    let side1_surf = SurfaceDef::plane(p1_bot, e_dir);
    let side1_dom = plane_domain(&side1_surf, &[p1_bot, p1_top, c1_bot, c1_top, center_1]);
    faces.push(make_face(
        builder,
        body,
        side1_surf,
        side1_dom,
        Sense::Forward,
        vec![side1_loop],
    ));

    PortalTopology {
        bot_edge: c_bot_edge,
        top_edge: c_top_edge,
        seam_0: c_seam_0,
        seam_1: c_seam_1,
        bot_v0: c_bot_v0,
        bot_v1: c_bot_v1,
        top_v0: c_top_v0,
        top_v1: c_top_v1,
    }
}

/// Detect 3D solid self-intersection between any non-adjacent pair of folded flanges via SAT on
/// their tightly-fitted 3D oriented bounding boxes (inset slightly to ignore tangent portals).
fn check_3d_flange_collisions(resolved: &ResolvedSheetMetal) -> Result<(), KernelError> {
    if resolved.flange_order.len() < 2 {
        return Ok(());
    }
    let mut adjacent: BTreeMap<(String, String), bool> = BTreeMap::new();
    for bend in resolved.bends.values() {
        adjacent.insert(
            (bend.parent_flange.clone(), bend.child_flange.clone()),
            true,
        );
        adjacent.insert(
            (bend.child_flange.clone(), bend.parent_flange.clone()),
            true,
        );
    }

    let obbs: Vec<(String, FlangeObb)> = resolved
        .flange_order
        .iter()
        .map(|id| {
            let f = &resolved.flanges[id];
            (id.clone(), flange_obb(f, resolved.thickness_mm))
        })
        .collect();

    for i in 0..obbs.len() {
        for j in (i + 1)..obbs.len() {
            let (ref id_a, ref obb_a) = obbs[i];
            let (ref id_b, ref obb_b) = obbs[j];
            if adjacent.contains_key(&(id_a.clone(), id_b.clone())) {
                continue;
            }
            if obb_intersects(obb_a, obb_b) {
                return Err(KernelError::unsupported(
                    Capability::Thickness,
                    format!(
                        "3D folded sheet metal self-intersection between flange `{id_a}` and flange `{id_b}`"
                    ),
                ));
            }
        }
    }
    Ok(())
}

struct FlangeObb {
    center: Point3,
    axes: [Vector3; 3],
    half: [f64; 3],
}

fn flange_obb(flange: &ResolvedFlange, thickness_mm: f64) -> FlangeObb {
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for seg in &flange.boundary {
        for p in [seg.start(), seg.end()] {
            u_min = u_min.min(p.x);
            u_max = u_max.max(p.x);
            v_min = v_min.min(p.y);
            v_max = v_max.max(p.y);
        }
    }
    let eps = 0.05;
    let hu = ((u_max - u_min) * 0.5 - eps).max(1e-4);
    let hv = ((v_max - v_min) * 0.5 - eps).max(1e-4);
    let hz = (thickness_mm * 0.5 - 1e-3).max(1e-4);
    let cu = 0.5 * (u_min + u_max);
    let cv = 0.5 * (v_min + v_max);
    let cz = 0.5 * thickness_mm;
    let f = &flange.frame_3d;
    FlangeObb {
        center: f.point_at(cu, cv, cz),
        axes: [f.x_axis, f.y_axis, f.normal],
        half: [hu, hv, hz],
    }
}

fn obb_intersects(a: &FlangeObb, b: &FlangeObb) -> bool {
    let d = b.center - a.center;
    let mut test_axes = Vec::with_capacity(15);
    test_axes.extend(a.axes);
    test_axes.extend(b.axes);
    for ax in a.axes {
        for bx in b.axes {
            let c = ax.cross(bx);
            if let Some(u) = c.normalized() {
                test_axes.push(u);
            }
        }
    }
    for axis in test_axes {
        let dist = d.dot(axis).abs();
        let ra = a.half[0] * a.axes[0].dot(axis).abs()
            + a.half[1] * a.axes[1].dot(axis).abs()
            + a.half[2] * a.axes[2].dot(axis).abs();
        let rb = b.half[0] * b.axes[0].dot(axis).abs()
            + b.half[1] * b.axes[1].dot(axis).abs()
            + b.half[2] * b.axes[2].dot(axis).abs();
        if dist >= ra + rb {
            return false;
        }
    }
    true
}

fn estimate_body_scale(resolved: &ResolvedSheetMetal) -> f64 {
    let mut max_coord = 1.0f64;
    for flange in resolved.flanges.values() {
        for seg in &flange.boundary {
            let p = flange
                .frame_3d
                .point_at(seg.start().x, seg.start().y, resolved.thickness_mm);
            max_coord = max_coord.max(p.x.abs()).max(p.y.abs()).max(p.z.abs());
        }
    }
    max_coord
}

fn add_vertex(builder: &mut Builder, body: &mut Body, point: Point3) -> EntityId {
    let id = builder.id();
    body.vertices.push(Vertex {
        id,
        point,
        tolerance: body.tolerance,
    });
    id
}

fn add_edge(
    builder: &mut Builder,
    body: &mut Body,
    curve: CurveDef,
    vertices: [EntityId; 2],
) -> EntityId {
    let id = builder.id();
    let reference = CurveRef(body.curves.len());
    body.curves.push(curve);
    body.edges.push(Edge {
        id,
        curve: reference,
        vertices,
        tolerance: body.tolerance,
    });
    id
}

fn make_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceDef,
    domain: Option<Domain>,
    sense: Sense,
    loops: Vec<Vec<(EntityId, Sense)>>,
) -> Face {
    let reference = SurfaceRef(body.surfaces.len());
    body.surfaces.push(surface);
    Face {
        id: builder.id(),
        surface: reference,
        loops: loops
            .into_iter()
            .enumerate()
            .map(|(idx, ring)| Loop {
                coedges: ring
                    .into_iter()
                    .map(|(edge, s)| Coedge {
                        edge,
                        sense: s,
                        pcurve: None,
                    })
                    .collect(),
                split: None,
                internal: idx > 0,
            })
            .collect(),
        sense,
        domain,
        tolerance: body.tolerance,
    }
}

fn plane_domain(surface: &SurfaceDef, points: &[Point3]) -> Option<Domain> {
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for &p in points {
        if let Some((u, v)) = crate::pcurve::parameters(surface, p) {
            u_min = u_min.min(u);
            u_max = u_max.max(u);
            v_min = v_min.min(v);
            v_max = v_max.max(v);
        }
    }
    (u_min.is_finite() && u_max.is_finite() && v_min.is_finite() && v_max.is_finite())
        .then(|| Domain::new(u_min, u_max, v_min, v_max))
}

fn cyl_domain(
    surface: &SurfaceDef,
    from: Point3,
    to: Point3,
    ccw: bool,
    v0: f64,
    v1: f64,
) -> Domain {
    if let SurfaceDef::Cylinder { origin, axis, .. } = surface {
        let a_from = CurveDef::angle_of(*origin, *axis, from);
        let a_to = CurveDef::angle_of(*origin, *axis, to);
        let mut span = a_to - a_from;
        if ccw {
            while span <= 0.0 {
                span += std::f64::consts::TAU;
            }
        } else {
            while span >= 0.0 {
                span -= std::f64::consts::TAU;
            }
        }
        let low = a_from.min(a_from + span);
        let high = a_from.max(a_from + span);
        Domain::new(low, high, v0, v1)
    } else {
        Domain::new(0.0, std::f64::consts::TAU, v0, v1)
    }
}

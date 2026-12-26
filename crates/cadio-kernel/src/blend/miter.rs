use super::*;

pub(super) fn blend_two_edge_miter_variable(
    body: &Body,
    ordered: &[(EntityId, bool)],
    laws: &[RadiusLaw],
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let (e0_id, fwd0) = ordered[0];
    let (e1_id, fwd1) = ordered[1];
    let r0 = solve_ribbon_data(body, e0_id, &laws[0], chord_width, tolerance)?;
    let r1 = solve_ribbon_data(body, e1_id, &laws[1], chord_width, tolerance)?;

    let f0_ids = [r0.face_a.id, r0.face_b.id];
    let f1_ids = [r1.face_a.id, r1.face_b.id];
    let shared_face = f0_ids
        .into_iter()
        .find(|f| f1_ids.contains(f))
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs the two edges to bound a common face")
        })?;

    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let v_corner = if fwd0 { e0.vertices[1] } else { e0.vertices[0] };
    let v_corner_pt = body
        .vertex(v_corner)
        .ok_or(KernelError::Degenerate {
            what: "missing v_corner",
        })?
        .point;

    let outer_face_0 = if r0.face_a.id == shared_face {
        r0.face_b.id
    } else {
        r0.face_a.id
    };
    let outer_face_1 = if r1.face_a.id == shared_face {
        r1.face_b.id
    } else {
        r1.face_a.id
    };
    let index = body.index();
    let e_unblended = index
        .edges_of_vertex(v_corner)
        .iter()
        .copied()
        .find(|&eid| {
            eid != e0_id && eid != e1_id && {
                let fs = index.faces_of_edge(eid);
                fs.contains(&outer_face_0) && fs.contains(&outer_face_1)
            }
        })
        .ok_or_else(|| {
            refuse("two-edge sharp variable corner needs an unblended third edge at the vertex")
        })?;

    // Coordinates are physical distances from the vertex. X and Z point
    // down the two original spines, Y along the third edge into the part.
    let tol = tolerance.linear();
    let axis = |id| {
        let edge = body.edge(id).ok_or_else(|| refuse("missing miter edge"))?;
        if !matches!(body.curve(edge.curve), Some(CurveDef::Line { .. })) {
            return Err(refuse("sharp miter requires straight edges"));
        }
        let far = edge.vertices[usize::from(edge.vertices[0] == v_corner)];
        let delta = body
            .vertex(far)
            .ok_or_else(|| refuse("missing miter endpoint"))?
            .point
            - v_corner_pt;
        Ok((
            delta
                .normalized()
                .ok_or_else(|| refuse("degenerate miter edge"))?,
            delta.length(),
            far,
        ))
    };
    let (x, lx, vx) = axis(e0_id)?;
    let (z, lz, vz) = axis(e1_id)?;
    let (y, ly, _) = axis(e_unblended)?;
    if !r0.convex
        || !r1.convex
        || [shared_face, outer_face_0, outer_face_1]
            .iter()
            .any(|&id| frame_of(body, id).is_none())
        || x.dot(y).abs().max(z.dot(y).abs()) > tolerance.angular()
    {
        return Err(refuse(
            "sharp miter needs two convex circular rolls normal to their common support",
        ));
    }
    let ends = |rib: &RibbonSolved, corner_last: bool| {
        let last = rib.radii.len() - 1;
        if corner_last {
            (rib.radii[last], rib.radii[0])
        } else {
            (rib.radii[0], rib.radii[last])
        }
    };
    let (r, rx) = ends(&r0, fwd0);
    let (other, rz) = ends(&r1, !fwd1);
    if (r - other).abs() > tol || ly - r <= tol {
        return Err(refuse("incompatible or exhausted miter contact"));
    }
    let a = (rx - r) / lx;
    let b = (rz - r) / lz;
    let c = x.dot(z);
    let sin = x.cross(z).length();
    let h = sin - a * c + b;
    let j = sin - b * c + a;
    if sin <= tolerance.angular() || h <= 0. || j <= 0. {
        return Err(refuse("miter contact rails do not meet inside the corner"));
    }

    // At X the quarter-circle section has radius r+a*X, and at Z
    // radius r+b*Z. Intersect both rolls instead of imposing a planar cut.
    // Write s=1-u, t=k*s+u, v=g*s*u+e*u². The homogeneous seam has
    // coordinates X=s², Y=2v², Z=s²t². Its denominator satisfies BOTH
    // D+a(X+cZ)=sin*Z+Y+2√sin*v*s*t and D+b(Z+cX)=sin*X+Y+2√sin*v*s,
    // the two circle equations on their inward branches. Expand in
    // s^(4-i)u^i, dividing the weights by the Bernstein coefficients.
    let k = (j / h).sqrt();
    let g = h * k / sin.sqrt();
    let e = (g + h / sin.sqrt()) / 2.;
    let mut seam = Vec::new();
    let mut weights = Vec::new();
    for i in 0..5 {
        let px = [1., 2., 1., 0., 0.][i];
        let py = [0., 0., 2. * g * g, 4. * g * e, 2. * e * e][i];
        let pz = [k * k, 2. * k, 1., 0., 0.][i];
        let cross = [0., 2. * g, 2. * (g + e), 2. * e, 0.][i];
        let d = (sin - b * c) * px - b * pz + py + sin.sqrt() * cross;
        if d <= 0. {
            return Err(refuse("miter lies outside the supports"));
        }
        seam.push(v_corner_pt + (x * px + y * py + z * pz) * (r / d));
        weights.push(d / [1., 4., 6., 4., 1.][i]);
    }
    let knots = vec![0., 0., 0., 0., 0., 1., 1., 1., 1., 1.];
    let p_shared = seam[0];
    let p_outer = seam[4];
    let miter_curve = cadio_model::NurbsCurve::new(4, seam.clone(), weights.clone(), knots.clone())
        .map_err(|_| refuse("invalid miter seam"))?;

    // A linear radius makes each roll ruled. Follow each generator
    // from the seam to the far normal plane. Scale homogeneous weights
    // as well as points to keep corresponding points on one generator.
    let clip = |rib: RibbonSolved,
                is_end: bool,
                dir: Vector3,
                length: f64,
                far: EntityId,
                radius: f64| {
        let mut points = Vec::new();
        let mut far_weights = Vec::new();
        for (&p, &w) in seam.iter().zip(&weights) {
            let delta = p - v_corner_pt;
            let along = delta.dot(dir);
            let local = r + (radius - r) * along / length;
            if local <= tol || along < -tol || length - along <= tol {
                return Err(refuse("miter exhausts a support rail"));
            }
            points.push(v_corner_pt + dir * length + (delta - dir * along) * (radius / local));
            far_weights.push(w * local / r);
        }
        let end = if is_end { 0 } else { rib.qa_pts.len() - 1 };
        let tip = v_corner_pt + dir * length;
        for (face, contact) in [
            (&rib.face_a, rib.qa_pts[end]),
            (&rib.face_b, rib.qb_pts[end]),
        ] {
            let side = if face.id == shared_face { 0 } else { 4 };
            if points[side].distance(contact) > tol {
                return Err(refuse("miter lies on the wrong side of a support"));
            }
            // A valid endpoint alone cannot prevent bridging a notch.
            // The entire strip removed from this support must be free of
            // any other edge or hole. The only cut boundary is the far end.
            let strip = [v_corner_pt, tip, contact, seam[side]];
            for coedge in face.loops.iter().flat_map(|l| &l.coedges) {
                let edge = body
                    .edge(coedge.edge)
                    .ok_or_else(|| refuse("missing support edge"))?;
                if edge.vertices.contains(&v_corner) {
                    continue;
                }
                let curve = body
                    .curve(edge.curve)
                    .ok_or_else(|| refuse("missing support curve"))?;
                if edge.vertices.contains(&far) {
                    let CurveDef::Line {
                        origin,
                        direction,
                        length,
                    } = curve
                    else {
                        return Err(refuse("miter needs a straight far support edge"));
                    };
                    let offset = contact - *origin;
                    let t = offset.dot(*direction);
                    if t <= tol || *length - t <= tol || offset.cross(*direction).length() > tol {
                        return Err(refuse("miter reaches beyond a far support edge"));
                    }
                } else if !clear_of_trim(curve, &strip, tol) {
                    return Err(refuse("miter would consume another support boundary"));
                }
            }
        }
        let cap = index
            .edges_of_vertex(far)
            .iter()
            .flat_map(|&eid| index.faces_of_edge(eid))
            .find(|&&f| f != rib.face_a.id && f != rib.face_b.id)
            .and_then(|&id| find_face(body, id))
            .ok_or_else(|| refuse("missing miter end face"))?;
        if index.edges_of_vertex(far).len() != 3 || frame_of(body, cap.id).is_none() {
            return Err(refuse("miter requires a simple planar end face"));
        }
        // The arc at the end alone cannot rule out a collision deeper
        // into the stock. Bound each untouched rim over the whole roll.
        let u = (points[0] - tip) * radius.recip();
        let v = (points[4] - tip) * radius.recip();
        let slope = (radius - r) / length;
        let clear = |hull: &[Point3], pad: f64, along: f64| {
            let station = |p: Point3| (p - v_corner_pt).dot(dir);
            if hull.iter().all(|&p| station(p) < -along - tol)
                || hull.iter().all(|&p| station(p) > length + along + tol)
            {
                return true;
            }
            // The removed corner lies behind the chord a+b=R.
            // Otherwise check clearance to the two tangent rays and
            // the arc. Both tests are convex in (a,b,R), so every
            // control point must pass the same test.
            let rise = slope.abs() * along;
            let section = |p: Point3| {
                let delta = p - v_corner_pt;
                let local = r + slope * station(p);
                (delta.dot(u), delta.dot(v), local)
            };
            // The support planes are local. Remote arms of a concave
            // part can extend beyond them without touching this roll.
            let margin = pad + tol;
            if [u, v].iter().any(|&axis| {
                hull.iter().all(|&p| (p - v_corner_pt).dot(axis) < -margin)
                    || hull
                        .iter()
                        .all(|&p| (p - v_corner_pt).dot(axis) > section(p).2 + rise + margin)
            }) {
                return true;
            }
            // For each first-quadrant unit normal n the supporting line
            // gives n·(a,b) - (n.x+n.y-1)R. Its spatial gradient has norm
            // at most hypot(1, (√2-1)*slope). A ball cannot use its full
            // radius both along the spine and across it at the same point.
            let spatial_margin = pad * 1_f64.hypot((std::f64::consts::SQRT_2 - 1.) * slope) + tol;
            hull.iter()
                .copied()
                .map(section)
                .all(|(a, b, local)| a + b > local + rise + std::f64::consts::SQRT_2 * margin)
                || hull.iter().copied().map(section).all(|(a, b, local)| {
                    let gap = |radius: f64| {
                        if a.min(b) >= radius {
                            a.min(b)
                        } else {
                            radius - (radius - a).max(0.).hypot((radius - b).max(0.))
                        }
                    };
                    gap(local + rise) > margin || gap(local) > spatial_margin
                })
        };
        // A curved interior can enter the roll even when its entire
        // rim is clear. Ruled faces are bounded by their end sections.
        for face in body.shells.iter().flat_map(|s| &s.faces) {
            let safe = match body.surface(face.surface) {
                Some(
                    SurfaceDef::Plane { .. }
                    | SurfaceDef::Cylinder { .. }
                    | SurfaceDef::Cone { .. }
                    | SurfaceDef::Extrusion { .. },
                ) => true,
                Some(SurfaceDef::Sphere { centre, radius }) => clear(&[*centre], *radius, *radius),
                Some(SurfaceDef::Nurbs(net)) => clear(&net.control.concat(), 0., 0.),
                _ => false,
            };
            if !safe {
                return Err(refuse("cannot certify miter surface clearance"));
            }
        }
        for edge in &body.edges {
            if edge.vertices.contains(&v_corner) || edge.vertices.contains(&far) {
                continue;
            }
            let curve = body
                .curve(edge.curve)
                .ok_or_else(|| refuse("missing miter boundary"))?;
            let safe = match curve {
                CurveDef::Line { .. } => clear(&[curve.point_at(0.), curve.point_at(1.)], 0., 0.),
                CurveDef::Nurbs(c) => clear(&c.control, 0., 0.),
                CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    ..
                } => clear(&[*centre], *radius, *radius * normal.cross(dir).length()),
                CurveDef::Ellipse {
                    centre,
                    normal,
                    major,
                    minor,
                    ..
                } => {
                    let pad = major.max(*minor);
                    clear(&[*centre], pad, pad * normal.cross(dir).length())
                }
                _ => false,
            };
            if !safe {
                return Err(refuse("miter would consume another boundary"));
            }
        }
        NurbsSurface::new(
            1,
            4,
            vec![seam.clone(), points],
            vec![weights.clone(), far_weights],
            vec![0., 0., 1., 1.],
            knots.clone(),
        )
        .map_err(|_| refuse("invalid ruled miter surface"))
    };
    let r0_clipped = clip(r0, fwd0, x, lx, vx, rx)?;
    let r1_clipped = clip(r1, !fwd1, z, lz, vz, rz)?;

    assemble_variable_miter_pair(
        body,
        e0_id,
        e1_id,
        fwd0,
        fwd1,
        v_corner,
        e_unblended,
        shared_face,
        outer_face_0,
        outer_face_1,
        p_shared,
        p_outer,
        CurveDef::Nurbs(miter_curve),
        r0_clipped,
        r1_clipped,
        y * -1.,
        tolerance,
    )
}

// Reject a footprint that cannot be separated from an untouched trim.
// Triangulate the setback for lines, bound curves by their hull or disk.
fn clear_of_trim(curve: &CurveDef, strip: &[Point3], tol: f64) -> bool {
    if matches!(curve, CurveDef::Line { .. }) {
        let line = [curve.point_at(0.), curve.point_at(1.), curve.point_at(0.)];
        return strip[1..].windows(2).all(|pair| {
            !crate::spatial::tris_within_distance([strip[0], pair[0], pair[1]], line, tol)
        });
    }
    let normal = (strip[1] - strip[0]).cross(strip[2] - strip[0]);
    (0..strip.len()).any(|i| {
        let from = strip[i];
        let Some(out) = (strip[(i + 1) % strip.len()] - from)
            .cross(normal)
            .normalized()
        else {
            return false;
        };
        let gap = |p: Point3| (p - from).dot(out);
        match curve {
            CurveDef::Nurbs(c) => c.control.iter().all(|&p| gap(p) > tol),
            CurveDef::Circle { centre, radius, .. } => gap(*centre) > radius + tol,
            CurveDef::Ellipse {
                centre,
                major,
                minor,
                ..
            } => gap(*centre) > major.max(*minor) + tol,
            _ => false,
        }
    })
}

#[allow(clippy::too_many_arguments)]
fn assemble_variable_miter_pair(
    body: &Body,
    e0_id: EntityId,
    e1_id: EntityId,
    fwd0: bool,
    fwd1: bool,
    v_corner: EntityId,
    e_unblended: EntityId,
    shared_face: EntityId,
    outer_face_0: EntityId,
    outer_face_1: EntityId,
    p_shared: Point3,
    p_outer: Point3,
    miter_curve: CurveDef,
    r0: NurbsSurface,
    r1: NurbsSurface,
    shared_normal: Vector3,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let e0 = body
        .edge(e0_id)
        .ok_or(KernelError::Degenerate { what: "missing e0" })?;
    let e1 = body
        .edge(e1_id)
        .ok_or(KernelError::Degenerate { what: "missing e1" })?;
    let v0_far = if fwd0 { e0.vertices[0] } else { e0.vertices[1] };
    let v1_far = if fwd1 { e1.vertices[1] } else { e1.vertices[0] };

    let mut sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        vertices: body
            .vertices
            .iter()
            .filter(|v| v.id != v_corner && v.id != v0_far && v.id != v1_far)
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|e| e.id != e0_id && e.id != e1_id)
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };

    let v_shared = sink.vertex_at(p_shared);
    let v_outer = sink.vertex_at(p_outer);
    let e_miter = sink.push_edge(miter_curve, [v_shared, v_outer]);

    if let Some(eu) = sink.edges.iter_mut().find(|e| e.id == e_unblended) {
        if eu.vertices[0] == v_corner {
            eu.vertices[0] = v_outer;
        } else if eu.vertices[1] == v_corner {
            eu.vertices[1] = v_outer;
        }
        if let (Some(pa), Some(pb)) = (
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[0])
                .map(|v| v.point),
            sink.vertices
                .iter()
                .find(|v| v.id == eu.vertices[1])
                .map(|v| v.point),
        ) {
            let cref = CurveRef(sink.curves.len());
            sink.curves.push(line_between(pa, pb));
            eu.curve = cref;
        }
    }

    let shared_far_to_near = |old_eid: EntityId, old_far_v: EntityId| -> bool {
        let Some(old_e) = body.edge(old_eid) else {
            return false;
        };
        let Some(sf) = find_face(body, shared_face) else {
            return false;
        };
        let Some(c) = sf
            .loops
            .iter()
            .flat_map(|l| &l.coedges)
            .find(|c| c.edge == old_eid)
        else {
            return false;
        };
        let (s, _) = directed(old_e, c.sense);
        s == old_far_v
    };
    let s0_far_to_near = shared_far_to_near(e0_id, v0_far);
    let s1_far_to_near = shared_far_to_near(e1_id, v1_far);

    let push_rib_rails_and_face =
        |sink: &mut Sink,
         patch: &NurbsSurface,
         shared_ftn: bool|
         -> Result<(Face, EntityId, EntityId, EntityId, Point3, Point3), KernelError> {
            // Use the boundary rows and columns themselves. A straight
            // contact rail can still have nonuniform rational parameters.
            let rail = |i: usize| {
                cadio_model::NurbsCurve::new(
                    patch.degree_u,
                    patch.control.iter().map(|row| row[i]).collect(),
                    patch.weights.iter().map(|row| row[i]).collect(),
                    patch.knots_u.clone(),
                )
                .map(CurveDef::Nurbs)
                .map_err(|_| refuse("invalid miter contact rail"))
            };
            let va1 = sink.vertex_at(patch.control[1][0]);
            let vb1 = sink.vertex_at(patch.control[1][4]);
            let e_ra = sink.push_edge(rail(0)?, [v_shared, va1]);
            let e_rb = sink.push_edge(rail(4)?, [v_outer, vb1]);
            let far_curve = cadio_model::NurbsCurve::new(
                patch.degree_v,
                patch.control[1].clone(),
                patch.weights[1].clone(),
                patch.knots_v.clone(),
            )
            .map_err(|_| refuse("invalid miter end arc"))?;
            let e_far = sink.push_edge(CurveDef::Nurbs(far_curve), [va1, vb1]);
            let (r_du, r_dv) = patch.domain();
            let rib_dom = Domain::new(r_du[0], r_du[1], r_dv[0], r_dv[1]);
            let rib_surface = SurfaceDef::Nurbs(Box::new(patch.clone()));
            use crate::surface_eval::SurfaceEval;
            let rib_n_mid = rib_surface
                .eval(0.5 * (r_du[0] + r_du[1]), 0.5 * (r_dv[0] + r_dv[1]))
                .normal;
            let rib_sense = if rib_n_mid.dot(shared_normal) >= 0.0 {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            let sref = sink.push_surface(rib_surface);

            // All patches run from seam to far end and shared to outer
            // support. PCurves follow edge parameters, independent of winding.
            let side = |edge, sense, from, to| Coedge {
                edge,
                sense,
                pcurve: Some(cadio_model::PCurve::Line2 { from, to }),
            };
            let [a, b, c, d] =
                [(0., 0.), (1., 0.), (1., 1.), (0., 1.)].map(|(u, v)| Point2::new(u, v));
            let mut coedges = vec![
                side(e_ra, Sense::Forward, a, b),
                side(e_far, Sense::Forward, b, c),
                side(e_rb, Sense::Reversed, d, c),
                side(e_miter, Sense::Reversed, a, d),
            ];
            if !shared_ftn {
                coedges.reverse();
                for c in &mut coedges {
                    c.sense = c.sense.flipped();
                }
            }
            let rib_face = Face {
                id: sink.builder.id(),
                surface: sref,
                sense: rib_sense,
                loops: vec![Loop {
                    coedges,
                    split: None,
                    internal: false,
                }],
                domain: Some(rib_dom),
                tolerance,
            };
            Ok((
                rib_face,
                e_ra,
                e_rb,
                e_far,
                patch.control[1][0],
                patch.control[1][4],
            ))
        };

    let (rib_face_0, ra0, rb0, e_far_0, pa_far_0, pb_far_0) =
        push_rib_rails_and_face(&mut sink, &r0, s0_far_to_near)?;
    let (rib_face_1, ra1, rb1, e_far_1, pa_far_1, pb_far_1) =
        push_rib_rails_and_face(&mut sink, &r1, s1_far_to_near)?;

    let replace_chain_coedges = |sink: &mut Sink,
                                 face: &mut Face,
                                 old_e: EntityId,
                                 new_e: EntityId,
                                 old_far_v: EntityId,
                                 far_pt: Point3,
                                 near_pt: Point3| {
        let new_verts = sink
            .edges
            .iter()
            .find(|e| e.id == new_e)
            .map(|e| e.vertices)
            .unwrap_or([v_shared, v_shared]);
        for l in &mut face.loops {
            let mut out_c = Vec::with_capacity(l.coedges.len());
            for c in &l.coedges {
                if c.edge == old_e
                    && let Some(old_edge) = body.edge(old_e)
                {
                    let (old_s, _) = directed(old_edge, c.sense);
                    let starts_at_far = old_s == old_far_v;
                    let target_start_pt = if starts_at_far { far_pt } else { near_pt };
                    let p0 = sink.point_of(new_verts[0]).unwrap_or(far_pt);
                    let p1 = sink.point_of(new_verts[1]).unwrap_or(near_pt);
                    let sense = if p0.distance(target_start_pt) <= p1.distance(target_start_pt) {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    };
                    out_c.push(Coedge {
                        edge: new_e,
                        sense,
                        pcurve: None,
                    });
                } else {
                    out_c.push(c.clone());
                }
            }
            l.coedges = out_c;
        }
        let v_far_new = sink.vertex_at(far_pt);
        for l in &mut face.loops {
            for c in &l.coedges {
                if let Some(ei) = sink.edges.iter().position(|e| e.id == c.edge) {
                    let mut upd = false;
                    for v in &mut sink.edges[ei].vertices {
                        if *v == old_far_v {
                            *v = v_far_new;
                            upd = true;
                        }
                    }
                    if upd {
                        let [ev0, ev1] = sink.edges[ei].vertices;
                        if let (Some(p0), Some(p1)) = (sink.point_of(ev0), sink.point_of(ev1)) {
                            let cref = CurveRef(sink.curves.len());
                            sink.curves.push(line_between(p0, p1));
                            sink.edges[ei].curve = cref;
                        }
                    }
                }
            }
        }
    };

    let mut occupants = Vec::with_capacity(body.shells.len());
    let mut rib_shell = 0usize;
    for (s_idx, shell) in body.shells.iter().enumerate() {
        let mut out_faces = shell.faces.clone();
        // Pass 1: update shared and outer faces first so `sink.edges` has the shortened far-end edges.
        for fc in &mut out_faces {
            if fc.id == shared_face {
                rib_shell = s_idx;
                replace_chain_coedges(&mut sink, fc, e0_id, ra0, v0_far, pa_far_0, p_shared);
                replace_chain_coedges(&mut sink, fc, e1_id, ra1, v1_far, pa_far_1, p_shared);
            } else if fc.id == outer_face_0 {
                replace_chain_coedges(&mut sink, fc, e0_id, rb0, v0_far, pb_far_0, p_outer);
            } else if fc.id == outer_face_1 {
                replace_chain_coedges(&mut sink, fc, e1_id, rb1, v1_far, pb_far_1, p_outer);
            }
        }
        // Pass 2: patch open gaps on remaining end-cap faces now that `sink.edges` reflects Pass 1.
        for fc in &mut out_faces {
            if fc.id == shared_face || fc.id == outer_face_0 || fc.id == outer_face_1 {
                continue;
            }
            for (arc_edge, pa, pb) in [(e_far_0, pa_far_0, pb_far_0), (e_far_1, pa_far_1, pb_far_1)]
            {
                for l in &mut fc.loops {
                    let n_c = l.coedges.len();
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
                        let next_start = sink.edges.iter().find(|e| e.id == next_c.edge).map(|e| {
                            if next_c.sense == Sense::Forward {
                                e.vertices[0]
                            } else {
                                e.vertices[1]
                            }
                        });
                        if let (Some(ce), Some(ns)) = (c_end, next_start)
                            && ce != ns
                            && let (Some(p0), Some(p1)) = (sink.point_of(ce), sink.point_of(ns))
                        {
                            if p0.distance(pa) <= tolerance.linear() * 32.0
                                && p1.distance(pb) <= tolerance.linear() * 32.0
                            {
                                patched.push(Coedge {
                                    edge: arc_edge,
                                    sense: Sense::Forward,
                                    pcurve: None,
                                });
                            } else if p0.distance(pb) <= tolerance.linear() * 32.0
                                && p1.distance(pa) <= tolerance.linear() * 32.0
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
        occupants.push(out_faces);
    }
    if let Some(shell) = occupants.get_mut(rib_shell) {
        shell.push(rib_face_0);
        shell.push(rib_face_1);
    }
    for shell in &mut occupants {
        for f in shell.iter_mut() {
            if matches!(
                sink.surfaces.get(f.surface.0),
                Some(SurfaceDef::Plane { .. })
            ) {
                for l in &mut f.loops {
                    for c in &mut l.coedges {
                        c.pcurve = None;
                    }
                }
            }
        }
    }
    finalize_blend_body(body, sink, occupants, &[e0_id, e1_id], tolerance)
}

pub(super) fn blend_variable_corner_component(
    body: &Body,
    comp_edges: &[EntityId],
    v_edges: &BTreeMap<u64, Vec<EntityId>>,
    law: &RadiusLaw,
    chord_width: Option<f64>,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let mut corner_r: BTreeMap<u64, f64> = BTreeMap::new();
    let index = body.index();
    for (&vid, inc) in v_edges {
        if inc.len() < 3 {
            continue;
        }
        let mut radii = Vec::with_capacity(inc.len());
        for &eid in inc {
            let e = body.edge(eid).ok_or(KernelError::Degenerate {
                what: "missing corner edge",
            })?;
            let r_edge = if let Some(w) = chord_width {
                constant_chordal_radius_for_edge(body, &index, eid, w, tolerance)
                    .unwrap_or_else(|| law.representative())
            } else {
                let s = if e.vertices[0].value() == vid {
                    0.0
                } else {
                    1.0
                };
                law.eval(s)
            };
            radii.push(r_edge);
        }
        let r0 = radii[0];
        if !radii
            .iter()
            .all(|&r| (r - r0).abs() <= tolerance.linear() * 64.0)
        {
            return Err(refuse(
                "incident edges meeting at an N >= 3 corner must evaluate to a matching corner radius",
            ));
        }
        corner_r.insert(vid, r0);
    }

    let (&_first_corner_vid, &r_corner) = corner_r
        .iter()
        .next()
        .ok_or_else(|| refuse("variable corner component has no shared corner vertex"))?;
    let mut plans = Vec::with_capacity(comp_edges.len());
    for &eid in comp_edges {
        plans.push(plan_of(
            body,
            &index,
            eid,
            Shape::Fillet(r_corner),
            tolerance,
        )?);
    }
    let mut base = ruled(body, &index, &plans, Shape::Fillet(r_corner), tolerance)?;
    if matches!(law, RadiusLaw::Constant(_)) || chord_width.is_some() {
        return Ok(base);
    }

    for &eid in comp_edges {
        let Some(orig_edge) = body.edge(eid) else {
            continue;
        };
        let v0 = orig_edge.vertices[0];
        let v1 = orig_edge.vertices[1];
        let r_start = corner_r
            .get(&v0.value())
            .copied()
            .unwrap_or_else(|| law.eval(0.0));
        let r_end = corner_r
            .get(&v1.value())
            .copied()
            .unwrap_or_else(|| law.eval(1.0));
        if (r_start - r_end).abs() <= tolerance.linear() * 32.0 {
            continue;
        }
        let free_at_0 = v_edges.get(&v0.value()).map_or(0, Vec::len) == 1;
        let free_at_1 = v_edges.get(&v1.value()).map_or(0, Vec::len) == 1;
        if !(free_at_0 ^ free_at_1) {
            continue;
        }
        let p0 = body.vertex(v0).map(|v| v.point);
        let p1 = body.vertex(v1).map(|v| v.point);
        if let (Some(p0), Some(p1)) = (p0, p1) {
            let free_pt = if free_at_0 { p0 } else { p1 };
            let r_free = if free_at_0 { r_start } else { r_end };
            let dir = (p1 - p0)
                .normalized()
                .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let faces = index.faces_of_edge(eid);
            if faces.len() == 2
                && let (Some(fa), Some(fb)) = (find_face(body, faces[0]), find_face(body, faces[1]))
                && let (
                    Some(SurfaceDef::Plane { normal: na, .. }),
                    Some(SurfaceDef::Plane { normal: nb, .. }),
                ) = (body.surface(fa.surface), body.surface(fb.surface))
            {
                let na_u = (if fa.sense == Sense::Forward {
                    *na
                } else {
                    *na * -1.0
                })
                .normalized();
                let nb_u = (if fb.sense == Sense::Forward {
                    *nb
                } else {
                    *nb * -1.0
                })
                .normalized();
                if let (Some(na_u), Some(nb_u)) = (na_u, nb_u) {
                    let in_a = inward_of(body, fa, na_u, dir, p0, p1);
                    let in_b = inward_of(body, fb, nb_u, dir, p0, p1);
                    if let (Some(in_a), Some(in_b)) = (in_a, in_b) {
                        let old_c = free_pt + (in_a + in_b) * r_corner;
                        let old_qa = free_pt + in_a * r_corner;
                        let old_qb = free_pt + in_b * r_corner;
                        let new_c = free_pt + (in_a + in_b) * r_free;
                        let new_qa = free_pt + in_a * r_free;
                        let new_qb = free_pt + in_b * r_free;
                        if let Ok(updated) = morph_corner_strip_far_end(
                            &base.body, old_c, old_qa, old_qb, new_c, new_qa, new_qb, r_free,
                            r_corner, tolerance,
                        ) {
                            base.body = updated;
                        }
                    }
                }
            }
        }
    }
    Ok(base)
}

#[allow(clippy::too_many_arguments)]
fn morph_corner_strip_far_end(
    body: &Body,
    old_c: Point3,
    old_qa: Point3,
    old_qb: Point3,
    new_c: Point3,
    new_qa: Point3,
    new_qb: Point3,
    r_free: f64,
    r_corner: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut out = body.clone();
    let reach = tolerance.linear() * 32.0;
    let va_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qa) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex a",
        })?;
    let vb_id = out
        .vertices
        .iter()
        .find(|v| v.point.distance(old_qb) <= reach)
        .map(|v| v.id)
        .ok_or(KernelError::Degenerate {
            what: "missing far vertex b",
        })?;
    for v in &mut out.vertices {
        if v.id == va_id {
            v.point = new_qa;
        } else if v.id == vb_id {
            v.point = new_qb;
        }
    }
    let strip_idx = out
        .shells
        .iter()
        .flat_map(|s| &s.faces)
        .position(|f| {
            matches!(out.surface(f.surface), Some(SurfaceDef::Cylinder { .. }))
                && f.loops.iter().flat_map(|l| &l.coedges).any(|c| {
                    out.edge(c.edge)
                        .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
                })
        })
        .ok_or(KernelError::Degenerate {
            what: "strip cylinder not found",
        })?;
    let strip_face = out.shells[0].faces[strip_idx].clone();
    let far_arc_eid = strip_face
        .loops
        .iter()
        .flat_map(|l| &l.coedges)
        .map(|c| c.edge)
        .find(|&eid| {
            out.edge(eid)
                .is_some_and(|e| e.vertices.contains(&va_id) && e.vertices.contains(&vb_id))
        })
        .ok_or(KernelError::Degenerate {
            what: "far cross arc missing",
        })?;
    let cyl_axis = match out.surface(strip_face.surface) {
        Some(SurfaceDef::Cylinder { axis, .. }) => *axis,
        _ => Vector3::new(0.0, 0.0, 1.0),
    };
    if let Some(arc_c) = arc_between(new_c, cyl_axis, r_free, new_qa, new_qb)
        && let Some(edge_slot) = out.edges.iter_mut().find(|e| e.id == far_arc_eid)
    {
        let swapped = edge_slot.vertices[0] != va_id;
        let final_c = if swapped {
            arc_between(new_c, cyl_axis, r_free, new_qb, new_qa).unwrap_or(arc_c)
        } else {
            arc_c
        };
        let cref = edge_slot.curve;
        out.curves[cref.0] = final_c;
    }
    let mut corner_arc_eid = None;
    for c in &strip_face.loops[0].coedges {
        let Some(e) = out.edge(c.edge).cloned() else {
            continue;
        };
        if e.id != far_arc_eid && !e.vertices.contains(&va_id) && !e.vertices.contains(&vb_id) {
            corner_arc_eid = Some(e.id);
        }
    }
    for e_idx in 0..out.edges.len() {
        let eid = out.edges[e_idx].id;
        if eid == far_arc_eid {
            continue;
        }
        let vs = out.edges[e_idx].vertices;
        if (vs.contains(&va_id) || vs.contains(&vb_id))
            && let (Some(pa), Some(pb)) = (
                out.vertex(vs[0]).map(|v| v.point),
                out.vertex(vs[1]).map(|v| v.point),
            )
            && matches!(
                out.curve(out.edges[e_idx].curve),
                Some(CurveDef::Line { .. })
            )
        {
            let cref = out.edges[e_idx].curve;
            out.curves[cref.0] = line_between(pa, pb);
        }
    }
    let err = |what| KernelError::Degenerate { what };
    let corner_e = corner_arc_eid
        .and_then(|id| out.edge(id).cloned())
        .ok_or_else(|| err("corner arc missing"))?;
    let ca_pt = out
        .vertex(corner_e.vertices[0])
        .ok_or_else(|| err("corner arc vertex missing"))?
        .point;
    let cb_pt = out
        .vertex(corner_e.vertices[1])
        .ok_or_else(|| err("corner arc vertex missing"))?
        .point;
    let (ca, cb) = if ca_pt.distance(new_qa) <= ca_pt.distance(new_qb) {
        (ca_pt, cb_pt)
    } else {
        (cb_pt, ca_pt)
    };
    let c_corner_proj = ca + (old_c - old_qa);
    let corner_mid = {
        let d0 = (ca - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (cb - c_corner_proj)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (c_corner_proj + bis * (r_corner / w), w)
    };
    let far_mid = {
        let d0 = (new_qa - new_c)
            .normalized()
            .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
        let d2 = (new_qb - new_c)
            .normalized()
            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
        let w = (0.5 * (1.0 + d0.dot(d2))).max(1e-6).sqrt();
        let bis = (d0 + d2).normalized().unwrap_or(d0);
        (new_c + bis * (r_free / w), w)
    };
    let mut canal = NurbsSurface::new(
        1,
        2,
        vec![vec![new_qa, far_mid.0, new_qb], vec![ca, corner_mid.0, cb]],
        vec![vec![1.0, far_mid.1, 1.0], vec![1.0, corner_mid.1, 1.0]],
        vec![0.0, 0.0, 1.0, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .map_err(|_| KernelError::Degenerate {
        what: "canal NURBS strip failed",
    })?;
    for side in [
        crate::nurbs_ops::SurfaceSide::LowU,
        crate::nurbs_ops::SurfaceSide::HighU,
        crate::nurbs_ops::SurfaceSide::LowV,
        crate::nurbs_ops::SurfaceSide::HighV,
    ] {
        extrapolate_surface_if_low_span(&mut canal, side, 0.02);
    }
    use crate::surface_eval::SurfaceEval;
    let (du, dv) = canal.domain();
    let sref = SurfaceRef(out.surfaces.len());
    let sdef = SurfaceDef::Nurbs(Box::new(canal));
    let n_eval = sdef
        .eval(0.5 * (du[0] + du[1]), 0.5 * (dv[0] + dv[1]))
        .normal;
    let n_orig = (far_mid.0 - new_c).normalized().unwrap_or(n_eval);
    let sense = if n_eval.dot(n_orig) >= 0.0 {
        strip_face.sense
    } else {
        strip_face.sense.flipped()
    };
    out.surfaces.push(sdef);
    out.shells[0].faces[strip_idx].surface = sref;
    out.shells[0].faces[strip_idx].sense = sense;
    out.shells[0].faces[strip_idx].domain = Some(Domain::new(du[0], du[1], dv[0], dv[1]));
    for c in &mut out.shells[0].faces[strip_idx].loops[0].coedges {
        c.pcurve = None;
    }
    crate::pcurve::fill_pcurves(&mut out);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(out)
}

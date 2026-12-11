use super::*;

/// Turn a sphere cap's ring round until its winding is the side its own cell occupies.
///
/// A great-circle rim does not say which hemisphere the material is on from the ring alone; the
/// cell's probe does. The ring's area vector points to the cap the mesher will build, so it has to
/// point at the probe.
pub(super) fn orient_caps_by_probe(body: &mut Body, probes: &BTreeMap<EntityId, Point3>) {
    let mut flips: Vec<(usize, usize, usize)> = Vec::new();
    for (shell_index, shell) in body.shells.iter().enumerate() {
        for (face_index, face) in shell.faces.iter().enumerate() {
            let Some(probe) = probes.get(&face.id).copied() else {
                continue;
            };
            let Some(SurfaceDef::Sphere { centre, .. }) = body.surface(face.surface) else {
                continue;
            };
            if face.loops.len() != 1 || face.loops[0].coedges.is_empty() {
                continue;
            }
            let mut area = Vector3::new(0.0, 0.0, 0.0);
            for coedge in &face.loops[0].coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let Some(curve) = body.curve(edge.curve) else {
                    continue;
                };
                let steps: Vec<f64> = if coedge.sense == Sense::Forward {
                    (0..=8).map(|step| step as f64 / 8.0).collect()
                } else {
                    (0..=8).rev().map(|step| step as f64 / 8.0).collect()
                };
                for window in steps.windows(2) {
                    let one = curve.point_at(window[0]);
                    let two = curve.point_at(window[1]);
                    area = area
                        + (Vector3::from(one) - Vector3::from(*centre))
                            .cross(Vector3::from(two) - Vector3::from(*centre));
                }
            }
            if area.dot(Vector3::from(probe) - Vector3::from(*centre)) < 0.0 {
                let edges: Vec<EntityId> = face.loops[0]
                    .coedges
                    .iter()
                    .map(|coedge| coedge.edge)
                    .collect();
                flips.push((shell_index, face_index, 0));
                // The plane that closes this rim walks it the other way; turn its hole round too
                // so the rim is still one use each way and the hole keeps subtracting its area.
                for (other_shell, shell) in body.shells.iter().enumerate() {
                    for (other_face, other) in shell.faces.iter().enumerate() {
                        if other_shell == shell_index && other_face == face_index {
                            continue;
                        }
                        for (loop_index, loop_) in other.loops.iter().enumerate() {
                            if loop_index == 0 && !loop_.internal {
                                continue;
                            }
                            if loop_
                                .coedges
                                .iter()
                                .any(|coedge| edges.contains(&coedge.edge))
                            {
                                flips.push((other_shell, other_face, loop_index));
                            }
                        }
                    }
                }
            }
        }
    }
    flips.sort_unstable();
    flips.dedup();
    for (shell, face, loop_index) in flips {
        let Some(loop_) = body.shells[shell].faces[face].loops.get_mut(loop_index) else {
            continue;
        };
        loop_.coedges.reverse();
        for coedge in &mut loop_.coedges {
            coedge.sense = coedge.sense.flipped();
        }
    }
}

/// Raise every entity's tolerance to the loosest face it belongs to.
///
/// A splitter, a merge and a rewrite each state the grading they were given; an edge that ends up
/// bounding a face graded more loosely than itself is restated at that face's tolerance, because a
/// tolerance may only ever be widened.
pub(super) fn normalize_tolerances(body: &mut Body) {
    let face_max = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.tolerance.linear)
        .fold(0.0_f64, f64::max);
    let edge_max = body
        .edges
        .iter()
        .map(|edge| edge.tolerance.linear)
        .fold(face_max, f64::max);
    for edge in &mut body.edges {
        if edge.tolerance.linear < edge_max {
            edge.tolerance.linear = edge_max;
        }
    }
    for vertex in &mut body.vertices {
        if vertex.tolerance.linear < edge_max {
            vertex.tolerance.linear = edge_max;
        }
    }
}

/// One coedge cut at every assembled vertex that stands on its curve.
pub(super) fn split_coedge(
    coedge: CellCoedge,
    vertices: &VertexTable,
    nodes: &[(Point3, CurveDef)],
    builder: &mut Builder,
    tolerance: Tolerance,
) -> Vec<CellCoedge> {
    // A free-form rim is already cut at the crossing its own splitter found; re-cutting it by
    // sampling would move its ends off the arcs it shares with the face across it.
    if matches!(coedge.curve, CurveDef::CylinderSeam { .. }) {
        return vec![coedge];
    }
    let admit = (tolerance.linear * 100.0).max(1e-9);
    let mut inserts: Vec<(f64, Point3)> = Vec::new();
    let start = coedge.curve.point_at(0.0);
    let end = coedge.curve.point_at(1.0);
    for (point, _) in &vertices.points {
        if point.distance(start) <= admit || point.distance(end) <= admit {
            continue;
        }
        if crate::validate::distance_to_curve(&coedge.curve, *point) > admit {
            continue;
        }
        // A node splits this rim only when a stated run along this same rim ends in it.
        let rides = nodes.iter().any(|(node, curve)| {
            node.distance(*point) <= admit
                && (curve_along(curve, &coedge.curve, admit)
                    || curve_along(&coedge.curve, curve, admit))
        });
        if !rides {
            continue;
        }
        let Some(t) = nearest_parameter(&coedge.curve, *point) else {
            continue;
        };
        if !(1e-9..=1.0 - 1e-9).contains(&t) {
            continue;
        }
        if inserts
            .iter()
            .any(|(stated, _)| (*stated - t).abs() <= 1e-9)
        {
            continue;
        }
        inserts.push((t, *point));
    }
    if inserts.is_empty() {
        return vec![coedge];
    }
    inserts.sort_by(|one, other| one.0.total_cmp(&other.0));
    let mut bounds = vec![0.0];
    bounds.extend(inserts.iter().map(|(t, _)| *t));
    bounds.push(1.0);
    let mut out = Vec::with_capacity(bounds.len() - 1);
    let endpoint = |t: f64, at_end: bool| -> Point3 {
        if let Some((_, point)) = inserts
            .iter()
            .find(|(stated, _)| (*stated - t).abs() <= 1e-12)
        {
            return *point;
        }
        if at_end { coedge.to } else { coedge.from }
    };
    for pair in bounds.windows(2) {
        let (from, to) = (pair[0], pair[1]);
        if to - from <= 1e-12 {
            continue;
        }
        let Some(curve) = curve_sub(&coedge.curve, from, to) else {
            continue;
        };
        let pcurve = coedge
            .pcurve
            .as_ref()
            .and_then(|stated| pcurve_sub(stated, from, to));
        out.push(CellCoedge {
            curve,
            from: endpoint(from, false),
            to: endpoint(to, true),
            pcurve,
            sense: coedge.sense,
        });
    }
    let _ = builder;
    if out.is_empty() {
        return vec![coedge];
    }
    // A reversed coedge walks its curve backwards, so the pieces are visited from the far end.
    if coedge.sense == Sense::Reversed {
        out.reverse();
    }
    out
}

/// Whether one stated run lies along another: its ends and middle are on the other curve.
pub(super) fn curve_along(inner: &CurveDef, outer: &CurveDef, admitted: f64) -> bool {
    [0.0, 0.5, 1.0]
        .iter()
        .all(|t| crate::validate::distance_to_curve(outer, inner.point_at(*t)) <= admitted)
}

/// The parameter on `curve` nearest `point`, by a sampled seed and a golden-section refinement.
pub(super) fn nearest_parameter(curve: &CurveDef, point: Point3) -> Option<f64> {
    const STEPS: usize = 64;
    let mut best = (0usize, f64::INFINITY);
    for step in 0..=STEPS {
        let t = step as f64 / STEPS as f64;
        let distance = curve.point_at(t).distance(point);
        if distance < best.1 {
            best = (step, distance);
        }
    }
    let mut low = (best.0.saturating_sub(1)) as f64 / STEPS as f64;
    let mut high = ((best.0 + 1).min(STEPS)) as f64 / STEPS as f64;
    let ratio = (5.0_f64.sqrt() - 1.0) * 0.5;
    for _ in 0..48 {
        let one = high - (high - low) * ratio;
        let two = low + (high - low) * ratio;
        if curve.point_at(one).distance(point) <= curve.point_at(two).distance(point) {
            high = two;
        } else {
            low = one;
        }
    }
    Some((low + high) * 0.5)
}

/// The part of a 3D curve between two of its own parameters.
pub(super) fn curve_sub(curve: &CurveDef, from: f64, to: f64) -> Option<CurveDef> {
    match curve {
        CurveDef::Line { .. } => Some(CurveDef::line(curve.point_at(from), curve.point_at(to))),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span * from,
            span: span * (to - from),
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * from,
            span: span * (to - from),
        }),
        CurveDef::Nurbs(spline) => {
            // A split at either end is no split at all: the splitter refuses a parameter on the
            // domain's own boundary, and a piece that starts where the curve does must not ask.
            let tail = if from <= 1e-12 {
                spline.clone()
            } else {
                let [low, high] = spline.domain();
                let at = low + (high - low) * from;
                crate::nurbs_ops::split_curve(spline, at).ok()?.1
            };
            if to >= 1.0 - 1e-12 {
                return Some(CurveDef::Nurbs(tail));
            }
            let share = if from <= 1e-12 {
                to
            } else {
                (to - from) / (1.0 - from)
            };
            let [low, high] = tail.domain();
            let at = low + (high - low) * share;
            let (head, _) = crate::nurbs_ops::split_curve(&tail, at).ok()?;
            Some(CurveDef::Nurbs(head))
        }
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => Some(CurveDef::CylinderSeam {
            first_origin: *first_origin,
            first_axis: *first_axis,
            second_origin: *second_origin,
            second_axis: *second_axis,
            radius: *radius,
            branch: *branch,
            start: start + span * from,
            span: span * (to - from),
        }),
    }
}

/// The part of a parameter-plane curve between two of the 3D curve's own parameters.
pub(super) fn pcurve_sub(curve: &PCurve, from: f64, to: f64) -> Option<PCurve> {
    match curve {
        PCurve::Line2 { .. } => Some(PCurve::Line2 {
            from: curve.point_at(from),
            to: curve.point_at(to),
        }),
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => Some(PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span * from,
            span: span * (to - from),
        }),
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span * from,
            span: span * (to - from),
        }),
        PCurve::Nurbs2(spline) => {
            let lifted = cadio_model::NurbsCurve {
                degree: spline.degree,
                control: spline
                    .control
                    .iter()
                    .map(|point| Point3::new(point.x, point.y, 0.0))
                    .collect(),
                weights: spline.weights.clone(),
                knots: spline.knots.clone(),
            };
            let [low, high] = lifted.domain();
            let tail = if from <= 1e-12 {
                lifted.clone()
            } else {
                let at = low + (high - low) * from;
                crate::nurbs_ops::split_curve(&lifted, at).ok()?.1
            };
            let piece = if to >= 1.0 - 1e-12 {
                tail
            } else {
                let share = if from <= 1e-12 {
                    to
                } else {
                    (to - from) / (1.0 - from)
                };
                let [low, high] = tail.domain();
                let at = low + (high - low) * share;
                crate::nurbs_ops::split_curve(&tail, at).ok()?.0
            };
            Some(PCurve::Nurbs2(cadio_model::NurbsCurve2 {
                degree: piece.degree,
                control: piece
                    .control
                    .iter()
                    .map(|point| Point2::new(point.x, point.y))
                    .collect(),
                weights: piece.weights,
                knots: piece.knots,
            }))
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pcurve reversal
// ---------------------------------------------------------------------------------------------

/// The same pcurve read the other way: what a coedge needs when its edge's curve was unified in the
/// opposite direction from the one its own face stated.
pub(super) fn pcurve_reversed(pcurve: &PCurve) -> PCurve {
    match pcurve {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: *to,
            to: *from,
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        PCurve::Nurbs2(spline) => {
            let total = spline.knots.first().copied().unwrap_or(0.0)
                + spline.knots.last().copied().unwrap_or(1.0);
            PCurve::Nurbs2(cadio_model::NurbsCurve2 {
                degree: spline.degree,
                control: spline.control.iter().rev().copied().collect(),
                weights: spline.weights.iter().rev().copied().collect(),
                knots: spline.knots.iter().rev().map(|knot| total - knot).collect(),
            })
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Tangent-junction cell refinement
// ---------------------------------------------------------------------------------------------

/// Refine an `OnBoundary` cell classification at a tangent junction using normal-curvature
/// comparison `kappa_n(A)` vs `kappa_n(B)`.
pub(super) fn refine_tangent_boundary_cell(
    subface_body: &Body,
    subface: &Face,
    other: &Body,
    partner_id: EntityId,
    point: Point3,
    tolerance: Tolerance,
) -> Option<(PointLocation, Option<bool>)> {
    let partner_face = other
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|face| face.id == partner_id)?;
    let surf_a = subface_body.surface(subface.surface)?;
    let surf_b = other.surface(partner_face.surface)?;
    let max_dist = (tolerance.linear * 100.0).max(1e-6);
    let proj_a = surf_a.closest_point(point, subface.domain, tolerance.linear.max(1e-9))?;
    let proj_b = surf_b.closest_point(point, partner_face.domain, tolerance.linear.max(1e-9))?;
    if proj_a.distance > max_dist
        || proj_b.distance > max_dist
        || !crate::classify::point_in_face_uv(other, partner_face, (proj_b.u, proj_b.v), tolerance)
    {
        return None;
    }
    let sample_a = surf_a.eval(proj_a.u, proj_a.v);
    let (e1, e2) = CurveDef::basis(sample_a.normal);
    // Test principal tangent directions in T_p0; if both agree, use that classification.
    let mut vote_in = 0usize;
    let mut vote_out = 0usize;
    let mut vote_shared = 0usize;
    let mut vote_anti = 0usize;
    for dir in [e1, e2, e1 + e2, e1 - e2] {
        if let Some(class) = classify_tangent_junction(
            surf_a,
            (proj_a.u, proj_a.v),
            subface.sense,
            surf_b,
            (proj_b.u, proj_b.v),
            partner_face.sense,
            dir,
            tolerance,
        ) {
            match class {
                TangentCellClass::In => vote_in += 1,
                TangentCellClass::Out => vote_out += 1,
                TangentCellClass::OnShared => vote_shared += 1,
                TangentCellClass::OnAntiShared => vote_anti += 1,
            }
        }
    }
    if vote_in > 0 && vote_out == 0 {
        Some((PointLocation::Inside, None))
    } else if vote_out > 0 && vote_in == 0 {
        Some((PointLocation::Outside, None))
    } else if vote_shared > 0 && vote_in == 0 && vote_out == 0 {
        Some((
            PointLocation::OnBoundary {
                face: partner_id,
                distance: proj_b.distance,
            },
            Some(true),
        ))
    } else if vote_anti > 0 && vote_in == 0 && vote_out == 0 {
        Some((
            PointLocation::OnBoundary {
                face: partner_id,
                distance: proj_b.distance,
            },
            Some(false),
        ))
    } else {
        None
    }
}

/// Detect coincident planar surfaces when at least one surface is a flat `SurfaceDef::Nurbs`.
pub(super) fn flat_nurbs_coincident(
    surface_a: &SurfaceDef,
    domain_a: Option<Domain>,
    surface_b: &SurfaceDef,
    domain_b: Option<Domain>,
    tolerance: Tolerance,
) -> Option<bool> {
    if !matches!(surface_a, SurfaceDef::Nurbs(_)) && !matches!(surface_b, SurfaceDef::Nurbs(_)) {
        return None;
    }
    let linear_tol = (tolerance.linear * 10.0).max(1e-6);
    let angular_tol = tolerance.angular.max(1e-6);
    let as_plane = |surface: &SurfaceDef, domain: Option<Domain>| -> Option<(Point3, Vector3)> {
        match surface {
            SurfaceDef::Plane { origin, normal } => Some((*origin, normal.normalized()?)),
            SurfaceDef::Nurbs(nurbs) => {
                let ([du0, du1], [dv0, dv1]) = nurbs.domain();
                let (u0, u1, v0, v1) = match domain {
                    Some(d) => (d.u0, d.u1, d.v0, d.v1),
                    None => (du0, du1, dv0, dv1),
                };
                let mid = surface.eval((u0 + u1) * 0.5, (v0 + v1) * 0.5);
                let normal = mid.normal.normalized()?;
                for i in 0..=3 {
                    let u = u0 + (u1 - u0) * (i as f64 / 3.0);
                    for j in 0..=3 {
                        let v = v0 + (v1 - v0) * (j as f64 / 3.0);
                        let sample = surface.eval(u, v);
                        if (Vector3::from(sample.point) - Vector3::from(mid.point))
                            .dot(normal)
                            .abs()
                            > linear_tol
                        {
                            return None;
                        }
                        let sn = sample.normal.normalized()?;
                        if sn.dot(normal).abs() < 1.0 - angular_tol {
                            return None;
                        }
                    }
                }
                Some((mid.point, normal))
            }
            _ => None,
        }
    };
    let (oa, na) = as_plane(surface_a, domain_a)?;
    let (ob, nb) = as_plane(surface_b, domain_b)?;
    let dot = na.dot(nb);
    if dot.abs() < 1.0 - angular_tol {
        return None;
    }
    if (Vector3::from(ob) - Vector3::from(oa)).dot(na).abs() > linear_tol {
        return None;
    }
    Some(dot > 0.0)
}

//! Bounds for all of a shell, including curved interiors between its rims.
use super::*;

pub(super) fn needs_proof(body: &Body) -> bool {
    body.shells.len() > 1
        && body
            .shells
            .iter()
            .any(|s| !matches!(s.boundary, Some(SolidBoundary::Outer(_))))
}

/// Ruled faces lie between their boundary curves. For other surfaces
/// bound the full sphere or the positive-weight spline control net.
pub(super) fn shell_clears(
    body: &Body,
    shell: &Shell,
    dir: Vector3,
    skip: impl Fn(&Edge) -> bool,
    clear: impl Fn(&[Point3], f64, f64) -> bool,
) -> bool {
    shell.faces.iter().all(|face| {
        let safe = match body.surface(face.surface) {
            Some(
                SurfaceDef::Plane { .. }
                | SurfaceDef::Cylinder { .. }
                | SurfaceDef::Extrusion { .. },
            ) => true,
            // A truncated cone frustum strictly on one side of its apex is a ruled surface bounded
            // by its rims; only a cone face closing at its tip includes the apex pole.
            Some(SurfaceDef::Cone { apex, axis, .. }) => {
                let truncated_frustum = axis.normalized().is_some_and(|ua| {
                    let mut h_min = f64::INFINITY;
                    let mut h_max = f64::NEG_INFINITY;
                    for c in face.loops.iter().flat_map(|l| &l.coedges) {
                        if let Some(edge) = body.edge(c.edge) {
                            for vid in edge.vertices {
                                if let Some(v) = body.vertex(vid) {
                                    let h = (v.point - *apex).dot(ua);
                                    h_min = h_min.min(h);
                                    h_max = h_max.max(h);
                                }
                            }
                        }
                    }
                    h_min.is_finite()
                        && h_max.is_finite()
                        && h_max - h_min > 1e-6
                        && h_min * h_max > 0.0
                        && h_min.abs().min(h_max.abs()) > 1e-6
                });
                truncated_frustum || clear(&[*apex], 0., 0.)
            }
            Some(SurfaceDef::Sphere { centre, radius }) => clear(&[*centre], *radius, *radius),
            Some(SurfaceDef::Nurbs(net)) => clear(&net.control.concat(), 0., 0.),
            _ => false,
        };
        safe && face.loops.iter().flat_map(|l| &l.coedges).all(|c| {
            let Some(edge) = body.edge(c.edge) else {
                return false;
            };
            if skip(edge) {
                return true;
            }
            let Some(curve) = body.curve(edge.curve) else {
                return false;
            };
            match curve {
                CurveDef::Line { .. } => clear(&[curve.point_at(0.), curve.point_at(1.)], 0., 0.),
                CurveDef::Nurbs(c) => clear(&c.control, 0., 0.),
                CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    ..
                } => {
                    clear(&[*centre], *radius, *radius * normal.cross(dir).length())
                        || arc_aabb_clears(curve, &clear)
                }
                CurveDef::Ellipse {
                    centre,
                    normal,
                    major,
                    minor,
                    ..
                } => {
                    let pad = major.max(*minor);
                    clear(&[*centre], pad, pad * normal.cross(dir).length())
                        || arc_aabb_clears(curve, &clear)
                }
                _ => false,
            }
        })
    })
}

/// Certify a circular or elliptical arc via its exact trigonometric AABB's 8 corners.
/// Every point of the arc lies in the convex hull of those corners, so any convex clearance
/// predicate holding on all 8 corners holds across the entire arc without full-circle inflation.
fn arc_aabb_clears(curve: &CurveDef, clear: &impl Fn(&[Point3], f64, f64) -> bool) -> bool {
    let Some(bb) = crate::classify::curve_conservative_bounds(curve, 0.0, 1.0) else {
        return false;
    };
    let corners = [
        Point3::new(bb.min.x, bb.min.y, bb.min.z),
        Point3::new(bb.min.x, bb.min.y, bb.max.z),
        Point3::new(bb.min.x, bb.max.y, bb.min.z),
        Point3::new(bb.min.x, bb.max.y, bb.max.z),
        Point3::new(bb.max.x, bb.min.y, bb.min.z),
        Point3::new(bb.max.x, bb.min.y, bb.max.z),
        Point3::new(bb.max.x, bb.max.y, bb.min.z),
        Point3::new(bb.max.x, bb.max.y, bb.max.z),
    ];
    clear(&corners, 0., 0.)
}

/// An independent cavity must fit strictly inside the convex retained
/// section along the whole straight edge. This also excludes a cavity
/// wholly beyond a bevel, which an intersection-only test would miss.
pub(super) fn require_retained_cavities(
    body: &Body,
    plans: &[Plan],
    tol: f64,
) -> Result<(), KernelError> {
    if !needs_proof(body) {
        return Ok(());
    }
    let [plan] = plans else {
        return Err(refuse(
            "cannot certify cavity clearance across blend corners",
        ));
    };
    let on_support = |s: &Shell| s.faces.iter().any(|f| f.id == plan.sides[0].face);
    let Some(support) = body.shells.iter().find(|s| on_support(s)) else {
        return Err(refuse("missing blend shell"));
    };
    if matches!(support.boundary, Some(SolidBoundary::Void(_))) {
        return Err(refuse("cannot certify a cavity-side blend"));
    }
    // A blend modifies material strictly inside the finite prism spanned by the edge and its
    // setback rails. Any secondary shell separated from that expanded AABB along a world axis
    // is disjoint from both convex cut-off wedges and concave added fillets.
    let [a, b] = plan.sides;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut include = |pt: Point3| {
        lo[0] = lo[0].min(pt.x);
        lo[1] = lo[1].min(pt.y);
        lo[2] = lo[2].min(pt.z);
        hi[0] = hi[0].max(pt.x);
        hi[1] = hi[1].max(pt.y);
        hi[2] = hi[2].max(pt.z);
    };
    for &end in &plan.points {
        include(end);
        include(end + a.inward * plan.setbacks[0]);
        include(end + b.inward * plan.setbacks[1]);
    }
    let pad = plan.setbacks[0].max(plan.setbacks[1]).abs() + tol * 16.0;
    for idx in 0..3 {
        lo[idx] -= pad;
        hi[idx] += pad;
    }
    let axes = [
        (0usize, Vector3::new(1.0, 0.0, 0.0)),
        (1usize, Vector3::new(0.0, 1.0, 0.0)),
        (2usize, Vector3::new(0.0, 0.0, 1.0)),
    ];
    let coord = |pt: Point3, idx: usize| match idx {
        0 => pt.x,
        1 => pt.y,
        _ => pt.z,
    };
    let aabb_separated = |shell: &Shell| -> bool {
        axes.iter().any(|&(idx, dir)| {
            shell_clears(
                body,
                shell,
                dir,
                |_| false,
                |pts, _, axial_pad| {
                    pts.iter()
                        .all(|&pt| coord(pt, idx) + axial_pad < lo[idx] - tol)
                },
            ) || shell_clears(
                body,
                shell,
                dir,
                |_| false,
                |pts, _, axial_pad| {
                    pts.iter()
                        .all(|&pt| coord(pt, idx) - axial_pad > hi[idx] + tol)
                },
            )
        })
    };
    if !plan.convex {
        for shell in body.shells.iter().filter(|s| !on_support(s)) {
            if !aabb_separated(shell) {
                return Err(refuse("blend would consume or touch another shell"));
            }
        }
        return Ok(());
    }
    let p = plan.points[0];
    let first = p + a.inward * plan.setbacks[0];
    let second = p + b.inward * plan.setbacks[1];
    let normal = (second - first)
        .cross(plan.direction)
        .normalized()
        .ok_or_else(|| refuse("degenerate blend section"))?;
    let retained = if normal.dot(first - p) > 0. {
        normal
    } else {
        normal * -1.
    };
    let gap = |point: Point3| {
        let Some(centre) = plan.centre else {
            return (point - first).dot(retained);
        };
        // The retained side of a circular fillet is the intersection
        // of its tangent half-planes. The worst normal is radial on
        // the arc, or one of the two support normals beyond its ends.
        let delta = point - centre;
        let largest = if delta.dot(a.inward) <= 0. && delta.dot(b.inward) <= 0. {
            delta.cross(plan.direction).length()
        } else {
            delta.dot(a.outward).max(delta.dot(b.outward))
        };
        centre.distance(first) - largest
    };
    for shell in body.shells.iter().filter(|s| !on_support(s)) {
        if aabb_separated(shell) {
            continue;
        }
        if !shell_clears(
            body,
            shell,
            plan.direction,
            |_| false,
            |points, pad, _| points.iter().all(|&pt| gap(pt) > pad + tol),
        ) {
            return Err(refuse("blend would consume or touch another shell"));
        }
    }
    Ok(())
}

/// Certify that every secondary shell (such as an internal `SolidBoundary::Void` cavity) lies
/// strictly outside the expanded bounding box of a single-edge rolling-ball blend ribbon on an
/// outer shell.
#[allow(clippy::too_many_arguments)]
pub(super) fn require_retained_cavities_for_ribbon(
    body: &Body,
    support_face: EntityId,
    spine_curve: Option<&CurveDef>,
    ribbon_nurbs: &NurbsSurface,
    rail_a: &CurveDef,
    rail_b: &CurveDef,
    law: &RadiusLaw,
    tol: f64,
) -> Result<(), KernelError> {
    if !needs_proof(body) {
        return Ok(());
    }
    let on_support = |s: &Shell| s.faces.iter().any(|f| f.id == support_face);
    let Some(support) = body.shells.iter().find(|s| on_support(s)) else {
        return Err(refuse("missing blend shell"));
    };
    if matches!(support.boundary, Some(SolidBoundary::Void(_))) {
        return Err(refuse("cannot certify a cavity-side blend"));
    }
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut include_pt = |p: Point3| {
        lo[0] = lo[0].min(p.x);
        lo[1] = lo[1].min(p.y);
        lo[2] = lo[2].min(p.z);
        hi[0] = hi[0].max(p.x);
        hi[1] = hi[1].max(p.y);
        hi[2] = hi[2].max(p.z);
    };
    for row in &ribbon_nurbs.control {
        for &pt in row {
            include_pt(pt);
        }
    }
    let mut include_curve = |cv: &CurveDef| match cv {
        CurveDef::Line { .. } => {
            include_pt(cv.point_at(0.0));
            include_pt(cv.point_at(1.0));
        }
        CurveDef::Nurbs(nc) => {
            for &pt in &nc.control {
                include_pt(pt);
            }
        }
        CurveDef::Circle { centre, radius, .. } => {
            include_pt(Point3::new(
                centre.x - radius,
                centre.y - radius,
                centre.z - radius,
            ));
            include_pt(Point3::new(
                centre.x + radius,
                centre.y + radius,
                centre.z + radius,
            ));
        }
        CurveDef::Ellipse {
            centre,
            major,
            minor,
            ..
        } => {
            let r = major.max(*minor);
            include_pt(Point3::new(centre.x - r, centre.y - r, centre.z - r));
            include_pt(Point3::new(centre.x + r, centre.y + r, centre.z + r));
        }
        _ => {
            for step in 0..=32 {
                include_pt(cv.point_at(step as f64 / 32.0));
            }
        }
    };
    if let Some(cv) = spine_curve {
        include_curve(cv);
    }
    include_curve(rail_a);
    include_curve(rail_b);
    if !lo.iter().all(|v| v.is_finite()) || !hi.iter().all(|v| v.is_finite()) {
        return Err(refuse("cannot certify cavity clearance for this blend"));
    }
    let max_radius = (0..=16)
        .map(|k| law.eval(k as f64 / 16.0))
        .fold(law.representative(), f64::max);
    let margin = max_radius.abs() + tol * 16.0;
    for a in 0..3 {
        lo[a] -= margin;
        hi[a] += margin;
    }
    let axes = [
        (0usize, Vector3::new(1.0, 0.0, 0.0)),
        (1usize, Vector3::new(0.0, 1.0, 0.0)),
        (2usize, Vector3::new(0.0, 0.0, 1.0)),
    ];
    let coord = |p: Point3, a: usize| match a {
        0 => p.x,
        1 => p.y,
        _ => p.z,
    };
    for shell in body.shells.iter().filter(|s| !on_support(s)) {
        let separated = axes.iter().any(|&(a, dir)| {
            shell_clears(
                body,
                shell,
                dir,
                |_| false,
                |pts, _, axial_pad| pts.iter().all(|&pt| coord(pt, a) + axial_pad < lo[a] - tol),
            ) || shell_clears(
                body,
                shell,
                dir,
                |_| false,
                |pts, _, axial_pad| pts.iter().all(|&pt| coord(pt, a) - axial_pad > hi[a] + tol),
            )
        });
        if !separated {
            return Err(refuse("cannot certify cavity clearance for this blend"));
        }
    }
    Ok(())
}

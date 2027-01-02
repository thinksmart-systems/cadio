//! 2D face bounding-box projection and edge-adjacency/seam classification for HLR.

use super::*;

pub(super) fn collect_occluding_faces<'a, 'c>(
    bodies: &[(&str, &'a Body)],
    basis: &CameraBasis,
    tol: Tolerance,
    tol_2d: f64,
    cache: &'c SceneFaceCache<'a>,
) -> Vec<OccludingFace<'a, 'c>> {
    let mut faces = Vec::new();
    for (body_index, (_, body)) in bodies.iter().enumerate() {
        let mut flat_face_index = 0usize;
        for shell in &body.shells {
            for face in &shell.faces {
                let prep = cache.face(body_index, flat_face_index);
                flat_face_index += 1;
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                if let SurfaceDef::Plane { normal, .. } = surface {
                    let oriented_n = if face.sense == Sense::Forward {
                        *normal
                    } else {
                        *normal * -1.0
                    };
                    if oriented_n.dot(basis.forward) >= -1e-12 {
                        continue;
                    }
                }
                let Some((min_2d, max_2d, min_depth)) =
                    compute_face_2d_bounds(body, face, surface, basis, tol, tol_2d)
                else {
                    continue;
                };
                faces.push(OccludingFace::new(
                    body_index,
                    face,
                    surface,
                    (min_2d, max_2d, min_depth),
                    prep,
                ));
            }
        }
    }
    faces
}

pub(super) fn compute_face_2d_bounds(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    basis: &CameraBasis,
    _tol: Tolerance,
    tol_2d: f64,
) -> Option<([f64; 2], [f64; 2], f64)> {
    let mut min_2d = [f64::INFINITY; 2];
    let mut max_2d = [f64::NEG_INFINITY; 2];
    let mut min_depth = f64::INFINITY;
    let mut any = false;

    let mut add_point = |p: Point3| {
        let (q, z) = basis.project(p);
        min_2d[0] = min_2d[0].min(q[0]);
        min_2d[1] = min_2d[1].min(q[1]);
        max_2d[0] = max_2d[0].max(q[0]);
        max_2d[1] = max_2d[1].max(q[1]);
        min_depth = min_depth.min(z);
        any = true;
    };

    let mut loop_points = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            if let Some(edge) = body.edge(coedge.edge) {
                for &v in &edge.vertices {
                    if let Some(vert) = body.vertex(v) {
                        add_point(vert.point);
                        loop_points.push(vert.point);
                    }
                }
                if let Some(curve) = body.curve(edge.curve) {
                    for k in 0..=8 {
                        let pt = curve.point_at(k as f64 / 8.0);
                        add_point(pt);
                        loop_points.push(pt);
                    }
                }
            }
        }
    }

    expand_bounds_for_surface(
        body,
        face,
        surface,
        basis,
        &loop_points,
        &mut min_2d,
        &mut max_2d,
        &mut min_depth,
        &mut any,
    );

    if !any {
        return None;
    }
    let diag = (max_2d[0] - min_2d[0]).hypot(max_2d[1] - min_2d[1]);
    let pad = (diag * 0.01).max(tol_2d * 16.0);
    Some((
        [min_2d[0] - pad, min_2d[1] - pad],
        [max_2d[0] + pad, max_2d[1] + pad],
        min_depth - pad,
    ))
}

pub(super) fn add_point_to_bounds(
    p: Point3,
    basis: &CameraBasis,
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    let (q, z) = basis.project(p);
    min_2d[0] = min_2d[0].min(q[0]);
    min_2d[1] = min_2d[1].min(q[1]);
    max_2d[0] = max_2d[0].max(q[0]);
    max_2d[1] = max_2d[1].max(q[1]);
    *min_depth = min_depth.min(z);
    *any = true;
}

#[allow(clippy::too_many_arguments)]
pub(super) fn add_cylinder_caps_to_bounds(
    origin: Point3,
    unit_a: Vector3,
    v_lo: f64,
    v_hi: f64,
    r: f64,
    basis: &CameraBasis,
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    for v in [v_lo, v_hi] {
        let (c2, zc) = basis.project(origin + unit_a * v);
        min_2d[0] = min_2d[0].min(c2[0] - r);
        min_2d[1] = min_2d[1].min(c2[1] - r);
        max_2d[0] = max_2d[0].max(c2[0] + r);
        max_2d[1] = max_2d[1].max(c2[1] + r);
        *min_depth = min_depth.min(zc - r);
        *any = true;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn expand_bounds_for_surface(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    basis: &CameraBasis,
    loop_points: &[Point3],
    min_2d: &mut [f64; 2],
    max_2d: &mut [f64; 2],
    min_depth: &mut f64,
    any: &mut bool,
) {
    match surface {
        SurfaceDef::Sphere { centre, radius } => {
            let (c2, zc) = basis.project(*centre);
            let r = radius.abs();
            min_2d[0] = min_2d[0].min(c2[0] - r);
            min_2d[1] = min_2d[1].min(c2[1] - r);
            max_2d[0] = max_2d[0].max(c2[0] + r);
            max_2d[1] = max_2d[1].max(c2[1] + r);
            *min_depth = min_depth.min(zc - r);
            *any = true;
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if let Some(unit_a) = axis.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                for p in loop_points {
                    let v = (*p - *origin).dot(unit_a);
                    v_lo = v_lo.min(v);
                    v_hi = v_hi.max(v);
                }
                if let Some(dom) = face.domain {
                    v_lo = v_lo.min(dom.v0);
                    v_hi = v_hi.max(dom.v1);
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    add_cylinder_caps_to_bounds(
                        *origin,
                        unit_a,
                        v_lo,
                        v_hi,
                        radius.abs(),
                        basis,
                        min_2d,
                        max_2d,
                        min_depth,
                        any,
                    );
                }
            }
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if let Some(unit_a) = axis.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                for p in loop_points {
                    let v = (*p - *apex).dot(unit_a);
                    v_lo = v_lo.min(v);
                    v_hi = v_hi.max(v);
                }
                if let Some(dom) = face.domain {
                    v_lo = v_lo.min(dom.v0);
                    v_hi = v_hi.max(dom.v1);
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    for v in [v_lo, v_hi] {
                        add_cylinder_caps_to_bounds(
                            *apex,
                            unit_a,
                            v,
                            v,
                            (slope * v).abs(),
                            basis,
                            min_2d,
                            max_2d,
                            min_depth,
                            any,
                        );
                    }
                }
            }
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let r_outer = major_radius.abs() + minor_radius.abs();
            let h = minor_radius.abs();
            if let Some(unit_a) = axis.normalized() {
                add_cylinder_caps_to_bounds(
                    *centre, unit_a, -h, h, r_outer, basis, min_2d, max_2d, min_depth, any,
                );
            } else {
                let (c2, zc) = basis.project(*centre);
                min_2d[0] = min_2d[0].min(c2[0] - r_outer);
                min_2d[1] = min_2d[1].min(c2[1] - r_outer);
                max_2d[0] = max_2d[0].max(c2[0] + r_outer);
                max_2d[1] = max_2d[1].max(c2[1] + r_outer);
                *min_depth = min_depth.min(zc - r_outer);
                *any = true;
            }
        }
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => {
            if let Some(unit_a) = axis_dir.normalized() {
                let mut v_lo = f64::INFINITY;
                let mut v_hi = f64::NEG_INFINITY;
                let mut r_max = 0.0_f64;
                let (t0, t1) = face.domain.map_or((0.0, 1.0), |d| (d.v0, d.v1));
                const STEPS: usize = 24;
                for k in 0..=STEPS {
                    let t = t0 + (t1 - t0) * (k as f64) / (STEPS as f64);
                    let pt = generator.point_at(t);
                    let d = pt - *axis_origin;
                    let along = d.dot(unit_a);
                    let radial = (d - unit_a * along).length();
                    v_lo = v_lo.min(along);
                    v_hi = v_hi.max(along);
                    r_max = r_max.max(radial);
                }
                if let CurveDef::Nurbs(nc) = generator.as_ref() {
                    for &pt in &nc.control {
                        let d = pt - *axis_origin;
                        let along = d.dot(unit_a);
                        let radial = (d - unit_a * along).length();
                        v_lo = v_lo.min(along);
                        v_hi = v_hi.max(along);
                        r_max = r_max.max(radial);
                    }
                }
                if v_lo.is_finite() && v_hi.is_finite() {
                    add_cylinder_caps_to_bounds(
                        *axis_origin,
                        unit_a,
                        v_lo,
                        v_hi,
                        r_max,
                        basis,
                        min_2d,
                        max_2d,
                        min_depth,
                        any,
                    );
                }
            }
        }
        SurfaceDef::Nurbs(ns) => {
            // Convex hull property of rational B-splines guarantees conservative bounds.
            for row in &ns.control {
                for &pt in row {
                    add_point_to_bounds(pt, basis, min_2d, max_2d, min_depth, any);
                }
            }
        }
        SurfaceDef::Offset { base, distance } => {
            expand_bounds_for_surface(
                body,
                face,
                base,
                basis,
                loop_points,
                min_2d,
                max_2d,
                min_depth,
                any,
            );
            if *any {
                let d = distance.abs();
                min_2d[0] -= d;
                min_2d[1] -= d;
                max_2d[0] += d;
                max_2d[1] += d;
                *min_depth -= d;
            }
        }
        SurfaceDef::Extrusion { .. } => {
            if let Some(dom) = curved_face_domain(body, face, surface) {
                const N: usize = 16;
                for i in 0..=N {
                    let u = dom.u0 + (dom.u1 - dom.u0) * (i as f64) / (N as f64);
                    for j in 0..=N {
                        let v = dom.v0 + (dom.v1 - dom.v0) * (j as f64) / (N as f64);
                        add_point_to_bounds(
                            surface.eval(u, v).point,
                            basis,
                            min_2d,
                            max_2d,
                            min_depth,
                            any,
                        );
                    }
                }
            }
        }
        SurfaceDef::Plane { .. } => {}
    }
}

pub(super) fn build_edge_adjacency(body: &Body) -> BTreeMap<EntityId, Vec<&Face>> {
    let mut map: BTreeMap<EntityId, Vec<&Face>> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    map.entry(coedge.edge).or_default().push(face);
                }
            }
        }
    }
    map
}

pub(super) fn is_seam_edge(body: &Body, refs: &[&Face], tol: Tolerance) -> bool {
    if refs.is_empty() {
        return false;
    }
    // Single periodic face using the same edge twice (e.g. cylinder/cone lateral seam).
    if refs.len() >= 2 && refs.iter().all(|f| f.id == refs[0].id) {
        return true;
    }
    // Smooth seam between two faces lying on the exact same analytic surface (e.g. two
    // hemispheres sharing an equator on one Sphere).
    if refs.len() == 2 && refs[0].id != refs[1].id {
        let (Some(s0), Some(s1)) = (body.surface(refs[0].surface), body.surface(refs[1].surface))
        else {
            return false;
        };
        return same_oriented_surface(s0, refs[0].sense, s1, refs[1].sense, tol.linear().max(1e-9));
    }
    false
}

pub(super) fn same_oriented_surface(
    a: &SurfaceDef,
    sa: Sense,
    b: &SurfaceDef,
    sb: Sense,
    tol: f64,
) -> bool {
    match (a, b) {
        (
            SurfaceDef::Sphere {
                centre: ca,
                radius: ra,
            },
            SurfaceDef::Sphere {
                centre: cb,
                radius: rb,
            },
        ) => sa == sb && ca.distance(*cb) <= tol && (ra - rb).abs() <= tol,
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let n0 = if sa == Sense::Forward {
                *na
            } else {
                *na * -1.0
            };
            let n1 = if sb == Sense::Forward {
                *nb
            } else {
                *nb * -1.0
            };
            n0.dot(n1) >= 1.0 - 1e-9 && ((*ob - *oa).dot(n0)).abs() <= tol
        }
        (
            SurfaceDef::Cylinder {
                origin: oa,
                axis: aa,
                radius: ra,
            },
            SurfaceDef::Cylinder {
                origin: ob,
                axis: ab,
                radius: rb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (aa.normalized(), ab.normalized()) else {
                return false;
            };
            let dot = ua.dot(ub);
            if dot.abs() < 1.0 - 1e-9 || (ra - rb).abs() > tol {
                return false;
            }
            let diff = *ob - *oa;
            let perp = diff - ua * diff.dot(ua);
            if perp.length() > tol {
                return false;
            }
            sa == sb
        }
        _ => false,
    }
}

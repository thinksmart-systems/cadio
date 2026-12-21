//! Analytic surface validation, transforms, orientation checks, and vertex intersection solving.

use cadio_model::{Body, CurveDef, EntityId, Face, Point3, Sense, SurfaceDef, Vector3};

use crate::error::KernelError;
use crate::surface_eval::SurfaceEval;

use super::{find_face, unsupported};

fn finite_point(p: Point3) -> bool {
    p.x.is_finite() && p.y.is_finite() && p.z.is_finite()
}

pub(super) fn finite_vector(v: Vector3) -> bool {
    v.x.is_finite() && v.y.is_finite() && v.z.is_finite()
}

pub(super) fn validate_surface(surface: &SurfaceDef, min_scale: f64) -> Result<(), KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            if !finite_point(*origin) || !finite_vector(*normal) || normal.normalized().is_none() {
                return Err(KernelError::Degenerate {
                    what: "plane must have finite origin and non-zero normal",
                });
            }
            Ok(())
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            if !finite_point(*origin)
                || !finite_vector(*axis)
                || axis.normalized().is_none()
                || !radius.is_finite()
                || *radius <= min_scale
            {
                return Err(KernelError::Degenerate {
                    what: "cylinder must have positive radius, finite origin, and non-zero axis",
                });
            }
            Ok(())
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            if !finite_point(*apex)
                || !finite_vector(*axis)
                || axis.normalized().is_none()
                || !slope.is_finite()
                || slope.abs() <= 1e-12
            {
                return Err(KernelError::Degenerate {
                    what: "cone must have non-zero slope, finite apex, and non-zero axis",
                });
            }
            Ok(())
        }
        SurfaceDef::Sphere { centre, radius } => {
            if !finite_point(*centre) || !radius.is_finite() || *radius <= min_scale {
                return Err(KernelError::Degenerate {
                    what: "sphere must have positive radius and finite centre",
                });
            }
            Ok(())
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            if !finite_point(*centre)
                || !finite_vector(*axis)
                || axis.normalized().is_none()
                || !major_radius.is_finite()
                || *major_radius <= min_scale
                || !minor_radius.is_finite()
                || *minor_radius <= min_scale
            {
                return Err(KernelError::Degenerate {
                    what: "torus must have positive radii, finite centre, and non-zero axis",
                });
            }
            Ok(())
        }
        SurfaceDef::Nurbs(ns) => ns.validate().map_err(|_| KernelError::Degenerate {
            what: "nurbs surface is not a well-formed rational B-spline surface",
        }),
        SurfaceDef::Offset { base, distance } => {
            if !distance.is_finite() {
                return Err(KernelError::Degenerate {
                    what: "offset surface must have a finite distance",
                });
            }
            validate_surface(base, min_scale)
        }
        _ => Err(unsupported(
            "surface kind is outside the direct modeling closure",
        )),
    }
}

pub(super) fn offset_surface(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    distance: f64,
) -> Result<SurfaceDef, KernelError> {
    let min_r = body.tolerance.linear().max(1e-9);
    let sense_sign = match face.sense {
        Sense::Forward => 1.0,
        Sense::Reversed => -1.0,
    };
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "plane normal is zero",
            })?;
            Ok(SurfaceDef::plane(*origin + n * (sense_sign * distance), n))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let new_radius = *radius + sense_sign * distance;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "cylinder offset collapses radius to zero or negative",
                });
            }
            Ok(SurfaceDef::cylinder(*origin, *axis, new_radius))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let new_radius = *radius + sense_sign * distance;
            if !new_radius.is_finite() || new_radius <= min_r {
                return Err(KernelError::Degenerate {
                    what: "sphere offset collapses radius to zero or negative",
                });
            }
            Ok(SurfaceDef::sphere(*centre, new_radius))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "cone axis is zero",
            })?;
            if !slope.is_finite() || slope.abs() <= 1e-12 {
                return Err(KernelError::Degenerate {
                    what: "cone slope is zero",
                });
            }
            // Shift apex along axis so the perpendicular distance between old and new cone
            // surfaces equals `sense_sign * distance`.
            let delta_apex = -sense_sign * distance * (1.0 + slope * slope).sqrt() / *slope;
            let new_apex = *apex + ax * delta_apex;
            // Verify none of the face's vertices collapse past the cone apex.
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(edge) = body.edge(coedge.edge) {
                        for vid in edge.vertices {
                            if let Some(v) = body.vertex(vid) {
                                let along = (v.point - new_apex).dot(ax);
                                let new_r = *slope * along;
                                if new_r <= min_r {
                                    return Err(KernelError::Degenerate {
                                        what: "cone offset collapses past apex",
                                    });
                                }
                            }
                        }
                    }
                }
            }
            Ok(SurfaceDef::cone(new_apex, ax, *slope))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let new_minor = *minor_radius + sense_sign * distance;
            if !new_minor.is_finite() || new_minor <= min_r {
                return Err(KernelError::Degenerate {
                    what: "torus offset collapses minor radius to zero or negative",
                });
            }
            Ok(SurfaceDef::torus(*centre, *axis, *major_radius, new_minor))
        }
        SurfaceDef::Offset {
            base,
            distance: base_dist,
        } => {
            let new_dist = *base_dist + sense_sign * distance;
            if !new_dist.is_finite() {
                return Err(KernelError::Degenerate {
                    what: "offset surface distance is not finite",
                });
            }
            let base_radius = match &**base {
                SurfaceDef::Cylinder { radius, .. } | SurfaceDef::Sphere { radius, .. } => {
                    Some(*radius)
                }
                SurfaceDef::Torus { minor_radius, .. } => Some(*minor_radius),
                _ => None,
            };
            if let Some(radius) = base_radius
                && (!(radius + new_dist).is_finite() || radius + new_dist <= min_r)
            {
                return Err(KernelError::Degenerate {
                    what: "offset surface collapses its base radius to zero or negative",
                });
            }
            Ok(SurfaceDef::offset((**base).clone(), new_dist))
        }
        SurfaceDef::Nurbs(ns) => {
            let (nu, nv) = (ns.control.len().max(9), ns.control[0].len().max(9));
            let ([u0, u1], [v0, v1]) = ns.domain();
            let mut grid = vec![vec![Point3::default(); nv]; nu];
            for (iu, row) in grid.iter_mut().enumerate() {
                let u = u0 + (u1 - u0) * iu as f64 / (nu - 1) as f64;
                for (iv, slot) in row.iter_mut().enumerate() {
                    let v = v0 + (v1 - v0) * iv as f64 / (nv - 1) as f64;
                    let eval = crate::nurbs_ops::evaluate_surface_d2(ns, u, v);
                    *slot = eval.point + eval.normal * (sense_sign * distance);
                }
            }
            let degree_u = ns.degree_u.min(nu - 1);
            let degree_v = ns.degree_v.min(nv - 1);
            let fitted = crate::nurbs_ops::fit_nurbs_surface(&grid, degree_u, degree_v)?;
            Ok(SurfaceDef::nurbs(fitted))
        }
        _ => Err(unsupported(
            "offset_faces supports only planar, cylindrical, conical, spherical, toroidal, offset, and NURBS faces",
        )),
    }
}

pub(super) fn translate_surface(
    surface: &SurfaceDef,
    translation: Vector3,
) -> Result<SurfaceDef, KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            Ok(SurfaceDef::plane(*origin + translation, *normal))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => Ok(SurfaceDef::cylinder(*origin + translation, *axis, *radius)),
        SurfaceDef::Cone { apex, axis, slope } => {
            Ok(SurfaceDef::cone(*apex + translation, *axis, *slope))
        }
        SurfaceDef::Sphere { centre, radius } => {
            Ok(SurfaceDef::sphere(*centre + translation, *radius))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => Ok(SurfaceDef::torus(
            *centre + translation,
            *axis,
            *major_radius,
            *minor_radius,
        )),
        SurfaceDef::Offset { base, distance } => Ok(SurfaceDef::offset(
            translate_surface(base, translation)?,
            *distance,
        )),
        SurfaceDef::Nurbs(ns) => {
            let mut translated = (**ns).clone();
            for row in &mut translated.control {
                for point in row {
                    *point = *point + translation;
                }
            }
            Ok(SurfaceDef::nurbs(translated))
        }
        _ => Err(unsupported(
            "move_faces supports only planar, cylindrical, conical, spherical, toroidal, offset, and NURBS faces",
        )),
    }
}

pub(super) fn check_face_outward_orientation(
    old_body: &Body,
    new_body: &Body,
    face_id: EntityId,
) -> Result<(), KernelError> {
    let old_face = find_face(old_body, face_id)?;
    let old_surface = old_body
        .surface(old_face.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "missing old face surface",
        })?;
    let new_face = find_face(new_body, face_id)?;
    let new_surface = new_body
        .surface(new_face.surface)
        .ok_or(KernelError::InvalidTopology {
            check: "missing new face surface",
        })?;

    let Some(outer) = new_face.outer_loop() else {
        return Err(KernelError::InvalidTopology {
            check: "face without loop",
        });
    };
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0usize;
    for coedge in &outer.coedges {
        if let Some(edge) = new_body.edge(coedge.edge)
            && let Some(curve) = new_body.curve(edge.curve)
        {
            sum = sum + Vector3::from(curve.point_at(0.5));
            count += 1;
        }
    }
    let sample_pt = if count > 0 {
        Point3::new(
            sum.x / count as f64,
            sum.y / count as f64,
            sum.z / count as f64,
        )
    } else {
        Point3::new(0.0, 0.0, 0.0)
    };

    let (_, old_surf_n) = signed_distance_and_normal(old_surface, sample_pt)?;
    let old_outward = match old_face.sense {
        Sense::Forward => old_surf_n,
        Sense::Reversed => old_surf_n * -1.0,
    };

    let (_, new_surf_n) = signed_distance_and_normal(new_surface, sample_pt)?;
    let new_outward = match new_face.sense {
        Sense::Forward => new_surf_n,
        Sense::Reversed => new_surf_n * -1.0,
    };

    if new_outward.dot(old_outward) <= 0.0 {
        return Err(KernelError::Degenerate {
            what: "replacement surface and sense orient the face inward",
        });
    }
    Ok(())
}

// -------------------------------------------------------------------------------------------------
// Vertex intersection solver
// -------------------------------------------------------------------------------------------------

pub(super) fn solve_vertex_intersection(
    seed: Point3,
    surfaces: &[SurfaceDef],
    tol: f64,
) -> Result<Point3, KernelError> {
    if surfaces.is_empty() {
        return Ok(seed);
    }

    // A vertex with just two incident supports can slide along their
    // section. Project the previous seam onto it, including after a tilt.
    if let [a, b] = surfaces
        && let Some(section) = super::sphere::section(a, b, tol)?
    {
        let delta = seed - section.centre;
        let radial = delta - section.normal * delta.dot(section.normal);
        let axis = radial.normalized().ok_or(KernelError::Degenerate {
            what: "no unique projection of the vertex onto the new section",
        })?;
        return Ok(section.centre + axis * section.radius);
    }

    // Collect planes and curved surfaces separately.
    let mut planes: Vec<(Point3, Vector3)> = Vec::new();
    let mut has_curved = false;
    for s in surfaces {
        match s {
            SurfaceDef::Plane { origin, normal } => {
                let n = normal.normalized().ok_or(KernelError::Degenerate {
                    what: "zero plane normal",
                })?;
                planes.push((*origin, n));
            }
            SurfaceDef::Cylinder { .. }
            | SurfaceDef::Cone { .. }
            | SurfaceDef::Sphere { .. }
            | SurfaceDef::Torus { .. }
            | SurfaceDef::Offset { .. }
            | SurfaceDef::Nurbs(_) => {
                has_curved = true;
            }
            _ => {
                return Err(unsupported(
                    "vertex intersection supports only analytic surfaces",
                ));
            }
        }
    }

    // Fast exact 3-plane solver when all incident surfaces are planes.
    if !has_curved
        && planes.len() >= 3
        && let Some(pt) = solve_best_three_planes(&planes)
    {
        // Check all incident planes are satisfied.
        for (o, n) in &planes {
            if (*o - pt).dot(*n).abs() > tol.max(1e-6) {
                return Err(KernelError::Degenerate {
                    what: "incident planes do not meet at a common vertex",
                });
            }
        }
        return Ok(pt);
    }

    // Fast exact 2-plane + 1-curved solver (common for cylinder/cone/sphere caps & fillets).
    if planes.len() >= 2
        && surfaces.len() - planes.len() == 1
        && let Some((line_origin, line_dir)) = best_two_plane_line(&planes)
        && let Some(curved) = surfaces
            .iter()
            .find(|s| !matches!(s, SurfaceDef::Plane { .. }))
        && let Some(pt) = intersect_line_with_curved(line_origin, line_dir, curved, seed, tol)
    {
        return Ok(pt);
    }

    // General damped Gauss-Newton solver starting from `seed`.
    let mut p = seed;
    for _ in 0..32 {
        let mut residuals = Vec::with_capacity(surfaces.len());
        let mut normals = Vec::with_capacity(surfaces.len());
        for s in surfaces {
            let (r, n) = signed_distance_and_normal(s, p)?;
            residuals.push(r);
            normals.push(n);
        }
        // Normal equations: (J^T J + lambda I) dx = -J^T r.
        // Use adaptive Tikhonov damping so rank-1 / rank-2 cases (e.g., 1 or 2 surfaces)
        // still project cleanly along the surface normal(s) without singular 3x3 determinant.
        let mut ata_base = [[0.0f64; 3]; 3];
        let mut atb = [0.0f64; 3];
        for (r, n) in residuals.iter().zip(normals.iter()) {
            let nv = [n.x, n.y, n.z];
            for i in 0..3 {
                atb[i] -= nv[i] * r;
                for j in 0..3 {
                    ata_base[i][j] += nv[i] * nv[j];
                }
            }
        }
        let mut dx_opt = None;
        for lambda in [1e-12, 1e-6, 1e-3] {
            let mut ata = ata_base;
            for (i, row) in ata.iter_mut().enumerate() {
                row[i] += lambda;
            }
            if let Some(dx) = solve_3x3(ata, atb) {
                dx_opt = Some(dx);
                break;
            }
        }
        let Some(dx) = dx_opt else {
            break;
        };
        let step = Vector3::new(dx[0], dx[1], dx[2]);
        if step.length() <= 1e-14 {
            break;
        }
        p = p + step;
    }

    // Verify final residual on all incident surfaces.
    for s in surfaces {
        let (r, _) = signed_distance_and_normal(s, p)?;
        if r.abs() > tol.max(1e-5) {
            return Err(KernelError::Degenerate {
                what: "incident faces do not meet at a common vertex",
            });
        }
    }
    Ok(p)
}

fn solve_best_three_planes(planes: &[(Point3, Vector3)]) -> Option<Point3> {
    let mut best_det = 0.0f64;
    let mut best: Option<Point3> = None;

    for i in 0..planes.len() {
        for j in (i + 1)..planes.len() {
            for k in (j + 1)..planes.len() {
                let (o1, n1) = planes[i];
                let (o2, n2) = planes[j];
                let (o3, n3) = planes[k];
                let det = n1.cross(n2).dot(n3).abs();
                if det > best_det && det > 1e-10 {
                    let a = [[n1.x, n1.y, n1.z], [n2.x, n2.y, n2.z], [n3.x, n3.y, n3.z]];
                    let b = [
                        n1.dot(Vector3::from(o1)),
                        n2.dot(Vector3::from(o2)),
                        n3.dot(Vector3::from(o3)),
                    ];
                    if let Some(sol) = solve_3x3(a, b) {
                        best_det = det;
                        best = Some(Point3::new(sol[0], sol[1], sol[2]));
                    }
                }
            }
        }
    }
    best
}

fn best_two_plane_line(planes: &[(Point3, Vector3)]) -> Option<(Point3, Vector3)> {
    let mut best_sin = 0.0f64;
    let mut best: Option<(Point3, Vector3)> = None;
    for i in 0..planes.len() {
        for j in (i + 1)..planes.len() {
            let (o1, n1) = planes[i];
            let (o2, n2) = planes[j];
            let cross = n1.cross(n2);
            let sin = cross.length();
            if sin > best_sin
                && sin > 1e-10
                && let Some((p0, dir)) = intersect_two_planes(o1, n1, o2, n2)
            {
                best_sin = sin;
                best = Some((p0, dir));
            }
        }
    }
    best
}

fn intersect_two_planes(
    o1: Point3,
    n1: Vector3,
    o2: Point3,
    n2: Vector3,
) -> Option<(Point3, Vector3)> {
    let dir = n1.cross(n2).normalized()?;
    let d1 = n1.dot(Vector3::from(o1));
    let d2 = n2.dot(Vector3::from(o2));
    // Solve with third equation `dir . p = 0`
    let a = [
        [n1.x, n1.y, n1.z],
        [n2.x, n2.y, n2.z],
        [dir.x, dir.y, dir.z],
    ];
    let sol = solve_3x3(a, [d1, d2, 0.0])?;
    Some((Point3::new(sol[0], sol[1], sol[2]), dir))
}

fn intersect_line_with_curved(
    line_origin: Point3,
    line_dir: Vector3,
    surface: &SurfaceDef,
    seed: Point3,
    tol: f64,
) -> Option<Point3> {
    let d = line_dir.normalized()?;
    match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized()?;
            let oc = line_origin - *origin;
            let d_perp = d - ax * d.dot(ax);
            let oc_perp = oc - ax * oc.dot(ax);
            let a = d_perp.dot(d_perp);
            if a <= 1e-14 {
                return None;
            }
            let b = 2.0 * d_perp.dot(oc_perp);
            let c = oc_perp.dot(oc_perp) - radius * radius;
            let disc = b * b - 4.0 * a * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / (2.0 * a);
            let t2 = (-b + sqrt_d) / (2.0 * a);
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            Some(if p1.distance(seed) <= p2.distance(seed) {
                p1
            } else {
                p2
            })
        }
        SurfaceDef::Sphere { centre, radius } => {
            let oc = line_origin - *centre;
            let b = 2.0 * d.dot(oc);
            let c = oc.dot(oc) - radius * radius;
            let disc = b * b - 4.0 * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / 2.0;
            let t2 = (-b + sqrt_d) / 2.0;
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            Some(if p1.distance(seed) <= p2.distance(seed) {
                p1
            } else {
                p2
            })
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized()?;
            let oc = line_origin - *apex;
            let d_ax = d.dot(ax);
            let oc_ax = oc.dot(ax);
            let d_perp = d - ax * d_ax;
            let oc_perp = oc - ax * oc_ax;
            let s2 = slope * slope;
            let a = d_perp.dot(d_perp) - s2 * d_ax * d_ax;
            let b = 2.0 * (d_perp.dot(oc_perp) - s2 * d_ax * oc_ax);
            let c = oc_perp.dot(oc_perp) - s2 * oc_ax * oc_ax;
            if a.abs() <= 1e-14 {
                if b.abs() <= 1e-14 {
                    return None;
                }
                return Some(line_origin + d * (-c / b));
            }
            let disc = b * b - 4.0 * a * c;
            if disc < -tol {
                return None;
            }
            let sqrt_d = disc.max(0.0).sqrt();
            let t1 = (-b - sqrt_d) / (2.0 * a);
            let t2 = (-b + sqrt_d) / (2.0 * a);
            let p1 = line_origin + d * t1;
            let p2 = line_origin + d * t2;
            let valid1 = *slope * (p1 - *apex).dot(ax) > 0.0;
            let valid2 = *slope * (p2 - *apex).dot(ax) > 0.0;
            match (valid1, valid2) {
                (true, true) => Some(if p1.distance(seed) <= p2.distance(seed) {
                    p1
                } else {
                    p2
                }),
                (true, false) => Some(p1),
                (false, true) => Some(p2),
                (false, false) => None,
            }
        }
        _ => None,
    }
}

fn signed_distance_and_normal(
    surface: &SurfaceDef,
    point: Point3,
) -> Result<(f64, Vector3), KernelError> {
    match surface {
        SurfaceDef::Plane { origin, normal } => {
            let n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "zero plane normal",
            })?;
            Ok(((point - *origin).dot(n), n))
        }
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            let off = point - *origin;
            let radial = off - ax * off.dot(ax);
            let r = radial.length();
            let n = radial.normalized().unwrap_or_else(|| CurveDef::basis(ax).0);
            Ok((r - *radius, n))
        }
        SurfaceDef::Sphere { centre, radius } => {
            let off = point - *centre;
            let r = off.length();
            let n = off.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0));
            Ok((r - *radius, n))
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "zero cone axis",
            })?;
            let off = point - *apex;
            let along = off.dot(ax);
            let radial_vec = off - ax * along;
            let r = radial_vec.length();
            let radial_dir = radial_vec
                .normalized()
                .unwrap_or_else(|| CurveDef::basis(ax).0);
            let inv_norm = 1.0 / (1.0 + slope * slope).sqrt();
            let dist = (r - slope * along) * inv_norm;
            let n = (radial_dir - ax * *slope)
                .normalized()
                .unwrap_or(radial_dir);
            Ok((dist, n))
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "zero torus axis",
            })?;
            let off = point - *centre;
            let along = off.dot(ax);
            let radial_vec = off - ax * along;
            let r = radial_vec.length();
            let radial_dir = radial_vec
                .normalized()
                .unwrap_or_else(|| CurveDef::basis(ax).0);
            let tube = radial_dir * (r - *major_radius) + ax * along;
            let dist = tube.length() - *minor_radius;
            let n = tube.normalized().unwrap_or(radial_dir);
            Ok((dist, n))
        }
        SurfaceDef::Offset { base, distance } => {
            let (dist, normal) = signed_distance_and_normal(base, point)?;
            Ok((dist - *distance, normal))
        }
        SurfaceDef::Nurbs(_) => {
            let projection = SurfaceEval::closest_point(surface, point, None, 1.0).ok_or(
                KernelError::Degenerate {
                    what: "NURBS surface closest point could not be found",
                },
            )?;
            let sample = SurfaceEval::eval(surface, projection.u, projection.v);
            let normal = sample.normal;
            let signed = (point - projection.point).dot(normal);
            Ok((signed, normal))
        }
        _ => Err(unsupported(
            "surface kind is outside the direct modeling closure",
        )),
    }
}

fn solve_3x3(a: [[f64; 3]; 3], b: [f64; 3]) -> Option<[f64; 3]> {
    let det = a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]);
    if det.abs() <= 1e-30 || !det.is_finite() {
        return None;
    }
    let inv = 1.0 / det;
    let x0 = (b[0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
        - a[0][1] * (b[1] * a[2][2] - a[1][2] * b[2])
        + a[0][2] * (b[1] * a[2][1] - a[1][1] * b[2]))
        * inv;
    let x1 = (a[0][0] * (b[1] * a[2][2] - a[1][2] * b[2])
        - b[0] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * b[2] - b[1] * a[2][0]))
        * inv;
    let x2 = (a[0][0] * (a[1][1] * b[2] - b[1] * a[2][1])
        - a[0][1] * (a[1][0] * b[2] - b[1] * a[2][0])
        + b[0] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
        * inv;
    Some([x0, x1, x2])
}

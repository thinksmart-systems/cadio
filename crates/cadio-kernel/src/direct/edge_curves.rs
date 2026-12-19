//! Edge curve recomputation and face domain updates for direct B-Rep modeling.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, CurveDef, Domain, Edge, EntityId, NurbsCurve, Point3, SurfaceDef, Tolerance, Vector3,
};

use crate::error::KernelError;
use crate::nurbs_ops;
use crate::pcurve::parameters;
use crate::ssi::{self, SsiOutcome};

use super::unsupported;

pub(super) fn recompute_seam_curve(
    surface: &SurfaceDef,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
) -> Result<CurveDef, KernelError> {
    match (surface, old_curve) {
        (SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }, CurveDef::Line { .. }) => {
            Ok(CurveDef::line(p0, p1))
        }
        (SurfaceDef::Sphere { centre, radius }, _) => {
            let r0 = Vector3::from(p0) - Vector3::from(*centre);
            let r1 = Vector3::from(p1) - Vector3::from(*centre);
            let normal = r0
                .cross(r1)
                .normalized()
                .or_else(|| r0.normalized().map(|dir| CurveDef::basis(dir).0))
                .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
            Ok(CurveDef::arc_between(
                *centre, normal, *radius, p0, p1, true,
            ))
        }
        _ => Ok(CurveDef::line(p0, p1)),
    }
}

pub(super) fn recompute_edge_curve(
    s_a: &SurfaceDef,
    s_b: &SurfaceDef,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    match (s_a, s_b) {
        (SurfaceDef::Plane { .. }, SurfaceDef::Plane { .. }) => Ok(CurveDef::line(p0, p1)),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
        )
        | (
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_cylinder(
            *p_orig,
            *p_norm,
            *c_orig,
            *c_ax,
            *radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Cone { apex, axis, slope },
        )
        | (
            SurfaceDef::Cone { apex, axis, slope },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_cone(
            *p_orig,
            *p_norm,
            *apex,
            *axis,
            *slope,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Sphere { centre, radius },
        )
        | (
            SurfaceDef::Sphere { centre, radius },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_sphere(
            *p_orig,
            *p_norm,
            *centre,
            *radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Cylinder {
                origin: o1,
                axis: a1,
                radius: r1,
            },
            SurfaceDef::Cylinder {
                origin: o2,
                axis: a2,
                radius: r2,
            },
        ) => {
            // Parallel or coaxial cylinders meet along vertical lines.
            let ax1 = a1.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            let ax2 = a2.normalized().ok_or(KernelError::Degenerate {
                what: "zero cylinder axis",
            })?;
            if ax1.cross(ax2).length() <= 1e-6 && !is_closed_edge {
                let _ = (o1, o2, r1, r2);
                Ok(CurveDef::line(p0, p1))
            } else {
                Err(unsupported(
                    "non-parallel cylinder-cylinder edge recomputation is outside this closure",
                ))
            }
        }
        (
            SurfaceDef::Sphere {
                centre: c1,
                radius: r1,
            },
            SurfaceDef::Sphere {
                centre: c2,
                radius: r2,
            },
        ) => {
            if c1.distance(*c2) <= tol && (r1 - r2).abs() <= tol && is_closed_edge {
                let (normal, start, span) = match old_curve {
                    CurveDef::Circle {
                        normal,
                        start,
                        span,
                        ..
                    } => (*normal, *start, *span),
                    _ => (Vector3::new(0.0, 0.0, 1.0), 0.0, std::f64::consts::TAU),
                };
                Ok(CurveDef::Circle {
                    centre: *c1,
                    normal,
                    radius: *r1,
                    start,
                    span,
                })
            } else {
                Err(unsupported(
                    "distinct sphere-sphere edge recomputation is outside this closure",
                ))
            }
        }
        (
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            },
        )
        | (
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            },
            SurfaceDef::Plane {
                origin: p_orig,
                normal: p_norm,
            },
        ) => intersect_plane_torus(
            *p_orig,
            *p_norm,
            *centre,
            *axis,
            *major_radius,
            *minor_radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        (
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            },
        )
        | (
            SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            },
            SurfaceDef::Cylinder {
                origin: c_orig,
                axis: c_ax,
                radius,
            },
        ) => intersect_cylinder_torus(
            *c_orig,
            *c_ax,
            *radius,
            *centre,
            *axis,
            *major_radius,
            *minor_radius,
            old_curve,
            p0,
            p1,
            is_closed_edge,
            tol,
        ),
        _ => recompute_edge_curve_via_ssi(s_a, s_b, p0, p1, is_closed_edge, tol),
    }
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_torus(
    p_orig: Point3,
    p_norm: Vector3,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "zero torus axis",
    })?;
    if pn.cross(ax).length() > 1e-7 {
        return Err(unsupported(
            "non-axial plane-torus intersection is outside this closure",
        ));
    }
    let along = (p_orig - centre).dot(ax);
    let h2 = minor_radius * minor_radius - along * along;
    if h2 < -tol * tol {
        return Err(KernelError::Degenerate {
            what: "plane misses the torus",
        });
    }
    let h = h2.max(0.0).sqrt();
    let off = p0 - centre;
    let seed_radial = (off - ax * off.dot(ax)).length();
    let outer = major_radius + h;
    let inner = major_radius - h;
    let radius = if inner > tol && (seed_radial - inner).abs() < (seed_radial - outer).abs() {
        inner
    } else {
        outer
    };
    let circle_centre = centre + ax * along;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => ax,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre: circle_centre,
            normal: old_normal,
            radius,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        circle_centre,
        old_normal,
        radius,
        p0,
        p1,
        ccw,
    ))
}

#[allow(clippy::too_many_arguments)]
fn intersect_cylinder_torus(
    c_orig: Point3,
    c_ax: Vector3,
    radius: f64,
    centre: Point3,
    axis: Vector3,
    major_radius: f64,
    minor_radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let cax = c_ax.normalized().ok_or(KernelError::Degenerate {
        what: "zero cylinder axis",
    })?;
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "zero torus axis",
    })?;
    if cax.cross(ax).length() > 1e-7 {
        return Err(unsupported(
            "non-parallel cylinder-torus intersection is outside this closure",
        ));
    }
    let offset = centre - c_orig;
    let perp = offset - ax * offset.dot(ax);
    let c_offset = c_orig - centre;
    let c_perp = c_offset - ax * c_offset.dot(ax);
    if perp.length().max(c_perp.length()) > tol.max(1e-7) {
        return Err(unsupported(
            "coaxial cylinder-torus intersection is outside this closure",
        ));
    }
    let radial_diff = radius - major_radius;
    let h2 = minor_radius * minor_radius - radial_diff * radial_diff;
    if h2 < -tol * tol {
        return Err(KernelError::Degenerate {
            what: "cylinder misses the torus",
        });
    }
    let h = h2.max(0.0).sqrt();
    let seed_axial = (p0 - centre).dot(ax);
    let axial = if (seed_axial + h).abs() < (seed_axial - h).abs() {
        -h
    } else {
        h
    };
    let circle_centre = centre + ax * axial;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => ax,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre: circle_centre,
            normal: old_normal,
            radius,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        circle_centre,
        old_normal,
        radius,
        p0,
        p1,
        ccw,
    ))
}

fn recompute_edge_curve_via_ssi(
    s_a: &SurfaceDef,
    s_b: &SurfaceDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    if is_closed_edge {
        return Err(unsupported(
            "closed-loop SSI edge recomputation is outside this closure",
        ));
    }
    let dom_a = surface_domain_around_points(s_a, p0, p1);
    let dom_b = surface_domain_around_points(s_b, p0, p1);
    let tolerance = Tolerance::stated(tol.max(1e-7), 1e-6, Tolerance::default().resolution())
        .unwrap_or_default();
    let outcome = ssi::intersect_surfaces(s_a, dom_a, s_b, dom_b, tolerance).map_err(|_| {
        unsupported("surface pair intersection is outside the direct modeling closure")
    })?;
    let SsiOutcome::Transverse { branches } = outcome else {
        return Err(unsupported(
            "surface pair intersection did not produce a transverse branch",
        ));
    };

    let endpoint_tol = (tol * 25.0).max(1e-4);
    for branch in &branches {
        let t0 = closest_param_on_nurbs(&branch.curve_3d, p0);
        let t1 = closest_param_on_nurbs(&branch.curve_3d, p1);
        if branch.curve_3d.point_at(t0).distance(p0) <= endpoint_tol
            && branch.curve_3d.point_at(t1).distance(p1) <= endpoint_tol
            && let Some(trimmed) = trim_nurbs_curve_between(&branch.curve_3d, t0, t1)
        {
            return Ok(CurveDef::Nurbs(trimmed));
        }
    }

    Err(unsupported(
        "surface pair intersection is outside the direct modeling closure",
    ))
}

fn surface_domain_around_points(surface: &SurfaceDef, p0: Point3, p1: Point3) -> Domain {
    if let SurfaceDef::Nurbs(ns) = surface {
        let ([u0, u1], [v0, v1]) = ns.domain();
        return Domain::new(u0, u1, v0, v1);
    }
    let (u0, v0) = parameters(surface, p0).unwrap_or((0.0, 0.0));
    let (u1, v1) = parameters(surface, p1).unwrap_or((1.0, 1.0));
    let u_min = u0.min(u1);
    let u_max = u0.max(u1);
    let v_min = v0.min(v1);
    let v_max = v0.max(v1);
    let u_pad = ((u_max - u_min) * 0.5).max(0.5);
    let v_pad = ((v_max - v_min) * 0.5).max(0.5);
    Domain::new(u_min - u_pad, u_max + u_pad, v_min - v_pad, v_max + v_pad)
}

fn closest_param_on_nurbs(curve: &NurbsCurve, target: Point3) -> f64 {
    let [low, high] = curve.domain();
    let samples = 64usize;
    let mut best_t = low;
    let mut best_d2 = f64::INFINITY;
    for i in 0..=samples {
        let t = low + (high - low) * (i as f64 / samples as f64);
        let d2 = curve.point_at(t).distance(target);
        if d2 < best_d2 {
            best_d2 = d2;
            best_t = t;
        }
    }
    let mut step = (high - low) / (samples as f64);
    for _ in 0..24 {
        let left = (best_t - step).max(low);
        let right = (best_t + step).min(high);
        let dl = curve.point_at(left).distance(target);
        let dr = curve.point_at(right).distance(target);
        if dl < best_d2 {
            best_d2 = dl;
            best_t = left;
        }
        if dr < best_d2 {
            best_d2 = dr;
            best_t = right;
        }
        step *= 0.5;
    }
    best_t
}

fn trim_nurbs_curve_between(curve: &NurbsCurve, t0: f64, t1: f64) -> Option<NurbsCurve> {
    let [low, high] = curve.domain();
    let (a, b, reversed) = if t0 <= t1 {
        (t0, t1, false)
    } else {
        (t1, t0, true)
    };
    if (b - a).abs() <= 1e-12 {
        return None;
    }
    let mut seg = curve.clone();
    if b < high - 1e-12 {
        seg = nurbs_ops::split_curve(&seg, b).ok()?.0;
    }
    if a > low + 1e-12 {
        seg = nurbs_ops::split_curve(&seg, a).ok()?.1;
    }
    if reversed {
        let mut pts = seg.control.clone();
        pts.reverse();
        let mut weights = seg.weights.clone();
        weights.reverse();
        let k_low = seg.knots[0];
        let k_high = seg.knots[seg.knots.len() - 1];
        let mut knots: Vec<f64> = seg
            .knots
            .iter()
            .rev()
            .map(|&k| k_low + k_high - k)
            .collect();
        if let Some(first) = knots.first_mut() {
            *first = k_low;
        }
        if let Some(last) = knots.last_mut() {
            *last = k_high;
        }
        seg = NurbsCurve::new(seg.degree, pts, weights, knots).ok()?;
    }
    Some(seg)
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_cylinder(
    p_orig: Point3,
    p_norm: Vector3,
    c_orig: Point3,
    c_ax: Vector3,
    radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let ax = c_ax.normalized().ok_or(KernelError::Degenerate {
        what: "zero cylinder axis",
    })?;
    let cos_phi = pn.dot(ax);

    if cos_phi.abs() <= 1e-9 {
        // Plane parallel to cylinder axis -> straight line(s).
        if is_closed_edge {
            return Err(KernelError::Degenerate {
                what: "closed edge cannot lie on plane-parallel cylinder intersection",
            });
        }
        return Ok(CurveDef::line(p0, p1));
    }

    if (cos_phi.abs() - 1.0).abs() <= 1e-9 {
        // Plane perpendicular to cylinder axis -> circle.
        let along = (p_orig - c_orig).dot(ax);
        let centre = c_orig + ax * along;
        let old_normal = match old_curve {
            CurveDef::Circle { normal, .. } => *normal,
            _ => pn,
        };
        if is_closed_edge {
            let (start, span) = match old_curve {
                CurveDef::Circle { start, span, .. } => (*start, *span),
                _ => (0.0, std::f64::consts::TAU),
            };
            return Ok(CurveDef::Circle {
                centre,
                normal: old_normal,
                radius,
                start,
                span,
            });
        }
        let ccw = match old_curve {
            CurveDef::Circle { span, .. } => *span >= 0.0,
            _ => true,
        };
        return Ok(CurveDef::arc_between(
            centre, old_normal, radius, p0, p1, ccw,
        ));
    }

    // Oblique plane-cylinder intersection -> ellipse.
    let along = (p_orig - c_orig).dot(pn) / cos_phi;
    let centre = c_orig + ax * along;
    let minor = radius;
    let major = radius / cos_phi.abs();
    let x_axis = (ax - pn * cos_phi)
        .normalized()
        .unwrap_or_else(|| CurveDef::basis(pn).0);
    let old_normal = match old_curve {
        CurveDef::Ellipse { normal, .. } | CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    let ellipse_normal = if old_normal.dot(pn) >= 0.0 {
        pn
    } else {
        pn * -1.0
    };
    let y_axis = ellipse_normal.cross(x_axis);
    let angle_of = |pt: Point3| {
        let off = pt - centre;
        (off.dot(y_axis) / minor).atan2(off.dot(x_axis) / major)
    };
    let (start, span) = if is_closed_edge {
        let old_span = match old_curve {
            CurveDef::Ellipse { span, .. } | CurveDef::Circle { span, .. } => *span,
            _ => std::f64::consts::TAU,
        };
        let span = if old_span < 0.0 {
            -std::f64::consts::TAU
        } else {
            std::f64::consts::TAU
        };
        (angle_of(p0), span)
    } else {
        let ccw = match old_curve {
            CurveDef::Ellipse { span, .. } | CurveDef::Circle { span, .. } => *span >= 0.0,
            _ => true,
        };
        let start = angle_of(p0);
        let end = angle_of(p1);
        let mut span = end - start;
        if ccw {
            while span <= 0.0 {
                span += std::f64::consts::TAU;
            }
        } else {
            while span >= 0.0 {
                span -= std::f64::consts::TAU;
            }
        }
        (start, span)
    };
    let _ = tol;
    Ok(CurveDef::Ellipse {
        centre,
        normal: ellipse_normal,
        x_axis,
        major,
        minor,
        start,
        span,
    })
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_cone(
    p_orig: Point3,
    p_norm: Vector3,
    apex: Point3,
    axis: Vector3,
    slope: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let ax = axis.normalized().ok_or(KernelError::Degenerate {
        what: "zero cone axis",
    })?;
    let cos_phi = pn.dot(ax);
    if (cos_phi.abs() - 1.0).abs() > 1e-9 {
        return Err(unsupported(
            "non-perpendicular plane-cone intersection is outside this closure",
        ));
    }
    let along = (p_orig - apex).dot(ax);
    let radius = slope * along;
    if !radius.is_finite() || radius <= tol {
        return Err(KernelError::Degenerate {
            what: "plane intersects cone at or beyond apex",
        });
    }
    let centre = apex + ax * along;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre,
            normal: old_normal,
            radius,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        centre, old_normal, radius, p0, p1, ccw,
    ))
}

#[allow(clippy::too_many_arguments)]
fn intersect_plane_sphere(
    p_orig: Point3,
    p_norm: Vector3,
    centre: Point3,
    radius: f64,
    old_curve: &CurveDef,
    p0: Point3,
    p1: Point3,
    is_closed_edge: bool,
    tol: f64,
) -> Result<CurveDef, KernelError> {
    let pn = p_norm.normalized().ok_or(KernelError::Degenerate {
        what: "zero plane normal",
    })?;
    let d = (p_orig - centre).dot(pn);
    let r2 = radius * radius - d * d;
    if r2 <= tol * tol {
        return Err(KernelError::Degenerate {
            what: "plane misses or is tangent to sphere",
        });
    }
    let circle_r = r2.sqrt();
    let circle_centre = centre + pn * d;
    let old_normal = match old_curve {
        CurveDef::Circle { normal, .. } => *normal,
        _ => pn,
    };
    if is_closed_edge {
        let (start, span) = match old_curve {
            CurveDef::Circle { start, span, .. } => (*start, *span),
            _ => (0.0, std::f64::consts::TAU),
        };
        return Ok(CurveDef::Circle {
            centre: circle_centre,
            normal: old_normal,
            radius: circle_r,
            start,
            span,
        });
    }
    let ccw = match old_curve {
        CurveDef::Circle { span, .. } => *span >= 0.0,
        _ => true,
    };
    Ok(CurveDef::arc_between(
        circle_centre,
        old_normal,
        circle_r,
        p0,
        p1,
        ccw,
    ))
}

pub(super) fn update_face_domains(body: &mut Body, face_ids: &BTreeSet<EntityId>) {
    let surfaces = body.surfaces.clone();
    let curves = body.curves.clone();
    let edges: BTreeMap<EntityId, Edge> = body.edges.iter().map(|e| (e.id, e.clone())).collect();

    for shell in &mut body.shells {
        for face in &mut shell.faces {
            if !face_ids.contains(&face.id) || face.domain.is_none() {
                continue;
            }
            let Some(surface) = surfaces.get(face.surface.0) else {
                continue;
            };
            let mut u_min = f64::INFINITY;
            let mut u_max = f64::NEG_INFINITY;
            let mut v_min = f64::INFINITY;
            let mut v_max = f64::NEG_INFINITY;

            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(pcurve) = &coedge.pcurve {
                        for step in 0..=8 {
                            let uv = pcurve.point_at(step as f64 / 8.0);
                            u_min = u_min.min(uv.x);
                            u_max = u_max.max(uv.x);
                            v_min = v_min.min(uv.y);
                            v_max = v_max.max(uv.y);
                        }
                    } else if let Some(edge) = edges.get(&coedge.edge)
                        && let Some(curve) = curves.get(edge.curve.0)
                    {
                        for step in 0..=8 {
                            if let Some((u, v)) =
                                parameters(surface, curve.point_at(step as f64 / 8.0))
                            {
                                u_min = u_min.min(u);
                                u_max = u_max.max(u);
                                v_min = v_min.min(v);
                                v_max = v_max.max(v);
                            }
                        }
                    }
                }
            }

            if u_min.is_finite() && u_max > u_min && v_min.is_finite() && v_max > v_min {
                face.domain = Some(Domain::new(u_min, u_max, v_min, v_max));
            }
        }
    }
}

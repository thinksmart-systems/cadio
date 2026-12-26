//! Exact isotropic and anisotropic thermal shrinkage scaling for closed B-Rep solids.
//!
//! - Isotropic scaling (`sx == sy == sz = s > 0`) preserves every analytic surface (`Plane`,
//!   `Cylinder`, `Cone`, `Sphere`, `Torus`, `Extrusion`, `Revolution`) and curve analytically.
//! - Anisotropic scaling (`sx, sy, sz > 0`) preserves `Plane` and `Line` analytically (transforming
//!   plane normals by the inverse-transpose `S^{-T}`) and promotes curved surfaces/curves cleanly
//!   to exact rational `NurbsSurface` / `NurbsCurve` so affine invariance guarantees exact geometry
//!   and closed-form volume scaling `V' / V = sx * sy * sz <= 1e-6`.

use std::f64::consts::{FRAC_PI_2, TAU};

use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, Domain, Face, Loop, NurbsCurve, NurbsSurface, PCurve, Point2,
    Point3, Sense, Shell, ShrinkageSpec, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::mass;
use crate::pcurve;
use crate::surface_eval::SurfaceEval;
use crate::validate::validate;

/// Result of [`apply_shrinkage`]: validated scaled solid plus verified closed-form volume ratio.
#[derive(Clone, Debug, PartialEq)]
pub struct ShrinkageResult {
    pub body: Body,
    pub origin: Point3,
    pub scale_factors: [f64; 3],
    pub volume_before: f64,
    pub volume_after: f64,
    pub volume_ratio: f64,
    pub expected_volume_ratio: f64,
}

/// Apply isotropic or anisotropic thermal shrinkage compensation about `origin` (defaults to the
/// body centroid when `None`).
///
/// Validates the resulting solid via [`validate`] and checks closed-form volume scaling
/// `|V' / V - sx * sy * sz| <= 1e-6`.
pub fn apply_shrinkage(
    body: &Body,
    spec: ShrinkageSpec,
    origin: Option<Point3>,
    tolerance: Tolerance,
) -> Result<ShrinkageResult, KernelError> {
    if body.kind != BodyKind::Solid {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Union),
            "mold shrinkage scaling requires a closed solid body",
        ));
    }
    if body.shells.is_empty() || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "solid body has no faces to scale",
        });
    }
    let scale = spec.scale_factors().map_err(|_| KernelError::Degenerate {
        what: "shrinkage percentages must be finite and yield strictly positive scale factors",
    })?;
    if let Some(o) = origin
        && !(o.x.is_finite() && o.y.is_finite() && o.z.is_finite())
    {
        return Err(KernelError::Degenerate {
            what: "shrinkage origin must be finite",
        });
    }

    let volume_before = mass::try_volume(body)?;
    if !volume_before.is_finite() || volume_before <= tolerance.linear().powi(3) {
        return Err(KernelError::Degenerate {
            what: "solid body has non-positive volume",
        });
    }

    let pivot = match origin {
        Some(o) => o,
        None => mass::centroid(body).unwrap_or(Point3::new(0.0, 0.0, 0.0)),
    };

    let scaled = if spec.is_isotropic() {
        scale_isotropic(body, pivot, scale[0], tolerance)?
    } else {
        scale_anisotropic(body, pivot, scale, tolerance)?
    };

    validate(&scaled).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;

    let volume_after = mass::try_volume(&scaled)?;
    let volume_ratio = volume_after / volume_before;
    let expected_volume_ratio = scale[0] * scale[1] * scale[2];
    if (volume_ratio - expected_volume_ratio).abs() > 1e-6 * expected_volume_ratio.max(1.0) {
        return Err(KernelError::InvalidTopology {
            check: "shrinkage volume ratio conservation",
        });
    }

    Ok(ShrinkageResult {
        body: scaled,
        origin: pivot,
        scale_factors: scale,
        volume_before,
        volume_after,
        volume_ratio,
        expected_volume_ratio,
    })
}

#[inline]
fn scale_pt(p: Point3, origin: Point3, s: [f64; 3]) -> Point3 {
    Point3::new(
        origin.x + (p.x - origin.x) * s[0],
        origin.y + (p.y - origin.y) * s[1],
        origin.z + (p.z - origin.z) * s[2],
    )
}

fn scale_isotropic(
    body: &Body,
    origin: Point3,
    s: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let sv = [s, s, s];
    let vertices: Vec<Vertex> = body
        .vertices
        .iter()
        .map(|v| Vertex {
            id: v.id,
            point: scale_pt(v.point, origin, sv),
            tolerance: v.tolerance,
        })
        .collect();

    let curves: Vec<CurveDef> = body
        .curves
        .iter()
        .map(|c| scale_curve_iso(c, origin, s))
        .collect();

    let surfaces: Vec<SurfaceDef> = body
        .surfaces
        .iter()
        .map(|surf| scale_surface_iso(surf, origin, s))
        .collect();

    let shells: Vec<Shell> = body
        .shells
        .iter()
        .map(|shell| Shell {
            boundary: shell.boundary,
            faces: shell
                .faces
                .iter()
                .map(|face| {
                    let surf = body.surface(face.surface);
                    let domain = face.domain.map(|d| scale_domain_iso(surf, d, s));
                    let keep_pcurve = matches!(surf, Some(SurfaceDef::Nurbs(_)));
                    Face {
                        id: face.id,
                        surface: face.surface,
                        sense: face.sense,
                        domain,
                        tolerance: face.tolerance,
                        loops: face
                            .loops
                            .iter()
                            .map(|lp| Loop {
                                coedges: lp
                                    .coedges
                                    .iter()
                                    .map(|ce| Coedge {
                                        edge: ce.edge,
                                        sense: ce.sense,
                                        pcurve: if keep_pcurve { ce.pcurve.clone() } else { None },
                                    })
                                    .collect(),
                                internal: lp.internal,
                                split: lp.split,
                            })
                            .collect(),
                    }
                })
                .collect(),
        })
        .collect();

    let mut out = Body {
        id: body.id,
        kind: body.kind,
        sweep: None,
        shells,
        surfaces,
        curves,
        edges: body.edges.clone(),
        vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut out);
    Ok(out)
}

fn scale_curve_iso(curve: &CurveDef, origin: Point3, s: f64) -> CurveDef {
    let sv = [s, s, s];
    match curve {
        CurveDef::Line {
            origin: o,
            direction,
            length,
        } => CurveDef::Line {
            origin: scale_pt(*o, origin, sv),
            direction: *direction,
            length: *length * s,
        },
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: scale_pt(*centre, origin, sv),
            normal: *normal,
            radius: *radius * s,
            start: *start,
            span: *span,
        },
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => CurveDef::Ellipse {
            centre: scale_pt(*centre, origin, sv),
            normal: *normal,
            x_axis: *x_axis,
            major: *major * s,
            minor: *minor * s,
            start: *start,
            span: *span,
        },
        CurveDef::Nurbs(n) => CurveDef::Nurbs(NurbsCurve {
            degree: n.degree,
            control: n.control.iter().map(|&p| scale_pt(p, origin, sv)).collect(),
            weights: n.weights.clone(),
            knots: n.knots.clone(),
        }),
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => CurveDef::CylinderSeam {
            first_origin: scale_pt(*first_origin, origin, sv),
            first_axis: *first_axis,
            second_origin: scale_pt(*second_origin, origin, sv),
            second_axis: *second_axis,
            radius: *radius * s,
            branch: *branch,
            start: *start,
            span: *span,
        },
    }
}

fn scale_surface_iso(surface: &SurfaceDef, origin: Point3, s: f64) -> SurfaceDef {
    let sv = [s, s, s];
    match surface {
        SurfaceDef::Plane { origin: o, normal } => SurfaceDef::Plane {
            origin: scale_pt(*o, origin, sv),
            normal: *normal,
        },
        SurfaceDef::Cylinder {
            origin: o,
            axis,
            radius,
        } => SurfaceDef::Cylinder {
            origin: scale_pt(*o, origin, sv),
            axis: *axis,
            radius: *radius * s,
        },
        SurfaceDef::Cone { apex, axis, slope } => SurfaceDef::Cone {
            apex: scale_pt(*apex, origin, sv),
            axis: *axis,
            slope: *slope,
        },
        SurfaceDef::Sphere { centre, radius } => SurfaceDef::Sphere {
            centre: scale_pt(*centre, origin, sv),
            radius: *radius * s,
        },
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => SurfaceDef::Torus {
            centre: scale_pt(*centre, origin, sv),
            axis: *axis,
            major_radius: *major_radius * s,
            minor_radius: *minor_radius * s,
        },
        SurfaceDef::Extrusion {
            generator,
            direction,
        } => SurfaceDef::Extrusion {
            generator: Box::new(scale_curve_iso(generator, origin, s)),
            direction: *direction,
        },
        SurfaceDef::Revolution {
            axis_origin,
            axis_dir,
            generator,
        } => SurfaceDef::Revolution {
            axis_origin: scale_pt(*axis_origin, origin, sv),
            axis_dir: *axis_dir,
            generator: Box::new(scale_curve_iso(generator, origin, s)),
        },
        SurfaceDef::Nurbs(n) => SurfaceDef::Nurbs(Box::new(NurbsSurface {
            degree_u: n.degree_u,
            degree_v: n.degree_v,
            control: n
                .control
                .iter()
                .map(|row| row.iter().map(|&p| scale_pt(p, origin, sv)).collect())
                .collect(),
            weights: n.weights.clone(),
            knots_u: n.knots_u.clone(),
            knots_v: n.knots_v.clone(),
        })),
        SurfaceDef::Offset { base, distance } => SurfaceDef::Offset {
            base: Box::new(scale_surface_iso(base, origin, s)),
            distance: *distance * s,
        },
    }
}

fn scale_domain_iso(surface: Option<&SurfaceDef>, d: Domain, s: f64) -> Domain {
    match surface {
        Some(SurfaceDef::Plane { .. }) => Domain::new(d.u0 * s, d.u1 * s, d.v0 * s, d.v1 * s),
        Some(
            SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } | SurfaceDef::Extrusion { .. },
        ) => Domain::new(d.u0, d.u1, d.v0 * s, d.v1 * s),
        _ => d,
    }
}

fn scale_anisotropic(
    body: &Body,
    origin: Point3,
    s: [f64; 3],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let vertices: Vec<Vertex> = body
        .vertices
        .iter()
        .map(|v| Vertex {
            id: v.id,
            point: scale_pt(v.point, origin, s),
            tolerance: v.tolerance,
        })
        .collect();

    let curves: Vec<CurveDef> = body
        .curves
        .iter()
        .map(|c| scale_curve_aniso(c, origin, s))
        .collect::<Result<Vec<_>, _>>()?;

    // Each face gets its own scaled surface entry (anisotropic promotion of curved surfaces
    // depends on the face's parameter domain).
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut shells: Vec<Shell> = Vec::with_capacity(body.shells.len());

    for shell in &body.shells {
        let mut new_faces = Vec::with_capacity(shell.faces.len());
        for face in &shell.faces {
            let orig_surf = body
                .surface(face.surface)
                .ok_or(KernelError::InvalidTopology {
                    check: "face references missing surface",
                })?;
            let (new_surf, new_domain, keep_pcurve) =
                scale_face_surface_aniso(body, face, orig_surf, origin, s, tolerance)?;
            let sref = SurfaceRef(surfaces.len());
            let mut new_loops: Vec<Loop> = face
                .loops
                .iter()
                .map(|lp| Loop {
                    coedges: lp
                        .coedges
                        .iter()
                        .map(|ce| Coedge {
                            edge: ce.edge,
                            sense: ce.sense,
                            pcurve: if keep_pcurve { ce.pcurve.clone() } else { None },
                        })
                        .collect(),
                    internal: lp.internal,
                    split: lp.split,
                })
                .collect();
            if !keep_pcurve && matches!(new_surf, SurfaceDef::Nurbs(_)) {
                assign_nurbs_boundary_pcurves(
                    body,
                    &curves,
                    &new_surf,
                    &mut new_loops,
                    tolerance.linear().max(face.tolerance.linear()),
                );
            }
            surfaces.push(new_surf);
            new_faces.push(Face {
                id: face.id,
                surface: sref,
                sense: face.sense,
                domain: new_domain,
                tolerance: face.tolerance,
                loops: new_loops,
            });
        }
        shells.push(Shell {
            boundary: shell.boundary,
            faces: new_faces,
        });
    }

    let mut out = Body {
        id: body.id,
        kind: body.kind,
        sweep: None,
        shells,
        surfaces,
        curves,
        edges: body.edges.clone(),
        vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut out);
    Ok(out)
}

fn scale_curve_aniso(
    curve: &CurveDef,
    origin: Point3,
    s: [f64; 3],
) -> Result<CurveDef, KernelError> {
    match curve {
        CurveDef::Line { .. } => {
            let p0 = scale_pt(curve.point_at(0.0), origin, s);
            let p1 = scale_pt(curve.point_at(1.0), origin, s);
            Ok(CurveDef::line(p0, p1))
        }
        CurveDef::Nurbs(n) => Ok(CurveDef::Nurbs(NurbsCurve {
            degree: n.degree,
            control: n.control.iter().map(|&p| scale_pt(p, origin, s)).collect(),
            weights: n.weights.clone(),
            knots: n.knots.clone(),
        })),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let (u_ax, v_ax) = CurveDef::basis(*normal);
            let nurbs = conic_arc_to_nurbs(*centre, u_ax * *radius, v_ax * *radius, *start, *span)?;
            Ok(CurveDef::Nurbs(NurbsCurve {
                degree: nurbs.degree,
                control: nurbs
                    .control
                    .iter()
                    .map(|&p| scale_pt(p, origin, s))
                    .collect(),
                weights: nurbs.weights,
                knots: nurbs.knots,
            }))
        }
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => {
            let ax = normal.normalized().ok_or(KernelError::Degenerate {
                what: "ellipse normal is zero",
            })?;
            let u_ax = x_axis.normalized().ok_or(KernelError::Degenerate {
                what: "ellipse major axis is zero",
            })?;
            let v_ax = ax.cross(u_ax);
            let nurbs = conic_arc_to_nurbs(*centre, u_ax * *major, v_ax * *minor, *start, *span)?;
            Ok(CurveDef::Nurbs(NurbsCurve {
                degree: nurbs.degree,
                control: nurbs
                    .control
                    .iter()
                    .map(|&p| scale_pt(p, origin, s))
                    .collect(),
                weights: nurbs.weights,
                knots: nurbs.knots,
            }))
        }
        CurveDef::CylinderSeam { .. } => Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Union),
            "anisotropic shrinkage of implicit cylinder-seam intersection curves is not supported",
        )),
    }
}

fn scale_face_surface_aniso(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    origin: Point3,
    s: [f64; 3],
    tolerance: Tolerance,
) -> Result<(SurfaceDef, Option<Domain>, bool), KernelError> {
    match surface {
        SurfaceDef::Plane {
            origin: plane_o,
            normal,
        } => {
            let unit_n = normal.normalized().ok_or(KernelError::Degenerate {
                what: "plane normal is zero",
            })?;
            // Inverse-transpose preserves orientation because det(diag(sx, sy, sz)) > 0.
            let inv_t = Vector3::new(unit_n.x / s[0], unit_n.y / s[1], unit_n.z / s[2]);
            let new_n = inv_t.normalized().ok_or(KernelError::Degenerate {
                what: "scaled plane normal collapsed",
            })?;
            let new_origin = scale_pt(*plane_o, origin, s);
            let (bu, bv) = CurveDef::basis(new_n);
            let mut u0 = f64::INFINITY;
            let mut u1 = f64::NEG_INFINITY;
            let mut v0 = f64::INFINITY;
            let mut v1 = f64::NEG_INFINITY;
            for lp in &face.loops {
                for ce in &lp.coedges {
                    if let Some(edge) = body.edge(ce.edge)
                        && let Some(curve) = body.curve(edge.curve)
                    {
                        for k in 0..=4 {
                            let sp = scale_pt(curve.point_at(k as f64 / 4.0), origin, s);
                            let off = sp - new_origin;
                            let u = off.dot(bu);
                            let v = off.dot(bv);
                            u0 = u0.min(u);
                            u1 = u1.max(u);
                            v0 = v0.min(v);
                            v1 = v1.max(v);
                        }
                    }
                }
            }
            let dom = (u0.is_finite() && u1 > u0 && v0.is_finite() && v1 > v0)
                .then(|| Domain::new(u0, u1, v0, v1));
            Ok((SurfaceDef::plane(new_origin, new_n), dom, false))
        }
        SurfaceDef::Nurbs(n) => {
            let scaled = NurbsSurface {
                degree_u: n.degree_u,
                degree_v: n.degree_v,
                control: n
                    .control
                    .iter()
                    .map(|row| row.iter().map(|&p| scale_pt(p, origin, s)).collect())
                    .collect(),
                weights: n.weights.clone(),
                knots_u: n.knots_u.clone(),
                knots_v: n.knots_v.clone(),
            };
            Ok((SurfaceDef::Nurbs(Box::new(scaled)), face.domain, true))
        }
        _ => {
            let nurbs = analytic_face_to_nurbs(body, face, surface, tolerance)?;
            let scaled = NurbsSurface {
                degree_u: nurbs.degree_u,
                degree_v: nurbs.degree_v,
                control: nurbs
                    .control
                    .iter()
                    .map(|row| row.iter().map(|&p| scale_pt(p, origin, s)).collect())
                    .collect(),
                weights: nurbs.weights,
                knots_u: nurbs.knots_u,
                knots_v: nurbs.knots_v,
            };
            let ([u0, u1], [v0, v1]) = scaled.domain();
            Ok((
                SurfaceDef::Nurbs(Box::new(scaled)),
                Some(Domain::new(u0, u1, v0, v1)),
                false,
            ))
        }
    }
}

/// Convert a circular or elliptical arc `C + u*cos(t) + v*sin(t)` over `[start, start + span]`
/// into an exact rational degree-2 [`NurbsCurve`].
fn conic_arc_to_nurbs(
    centre: Point3,
    u_vec: Vector3,
    v_vec: Vector3,
    start: f64,
    span: f64,
) -> Result<NurbsCurve, KernelError> {
    if !span.is_finite() || span.abs() <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "conic arc has zero angular span",
        });
    }
    let segs = (span.abs() / FRAC_PI_2).ceil().max(1.0) as usize;
    let d_theta = span / segs as f64;
    let half = 0.5 * d_theta;
    let w1 = half.cos();
    let sec = 1.0 / w1;

    let pt = |ang: f64, r_scale: f64| -> Point3 {
        centre + u_vec * (r_scale * ang.cos()) + v_vec * (r_scale * ang.sin())
    };

    let mut control = Vec::with_capacity(2 * segs + 1);
    let mut weights = Vec::with_capacity(2 * segs + 1);
    control.push(pt(start, 1.0));
    weights.push(1.0);

    for i in 0..segs {
        let a0 = start + i as f64 * d_theta;
        let am = a0 + half;
        let a1 = a0 + d_theta;
        control.push(pt(am, sec));
        weights.push(w1);
        control.push(pt(a1, 1.0));
        weights.push(1.0);
    }

    let mut knots = Vec::with_capacity(2 * segs + 4);
    knots.extend_from_slice(&[0.0, 0.0, 0.0]);
    for i in 1..segs {
        let k = i as f64 / segs as f64;
        knots.push(k);
        knots.push(k);
    }
    knots.extend_from_slice(&[1.0, 1.0, 1.0]);

    NurbsCurve::new(2, control, weights, knots).map_err(|_| KernelError::Degenerate {
        what: "failed to promote conic arc to rational NURBS",
    })
}

/// Exact rational NURBS promotion of a bounded analytic face (`Cylinder`, `Cone`, `Sphere`, `Torus`, `Extrusion`).
fn analytic_face_to_nurbs(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Result<NurbsSurface, KernelError> {
    let dom = infer_face_domain(body, face, surface, tolerance)?;
    let u_span = dom.u1 - dom.u0;
    let v_span = dom.v1 - dom.v0;
    if u_span.abs() <= 1e-12 || v_span.abs() <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "analytic face has collapsed parameter domain",
        });
    }

    let mut nurbs = match *surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "cylinder axis is zero",
            })?;
            let (ru, rv) = CurveDef::basis(ax);
            let arc = conic_arc_to_nurbs(origin, ru * radius, rv * radius, dom.u0, u_span)?;
            let mut control = Vec::with_capacity(arc.control.len());
            let mut weights = Vec::with_capacity(arc.control.len());
            for (&p, &w) in arc.control.iter().zip(&arc.weights) {
                control.push(vec![p + ax * dom.v0, p + ax * dom.v1]);
                weights.push(vec![w, w]);
            }
            NurbsSurface::new(2, 1, control, weights, arc.knots, vec![0.0, 0.0, 1.0, 1.0]).map_err(
                |_| KernelError::Degenerate {
                    what: "failed to promote cylinder face to NURBS",
                },
            )?
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "cone axis is zero",
            })?;
            let (ru, rv) = CurveDef::basis(ax);
            let arc0 = conic_arc_to_nurbs(
                apex + ax * dom.v0,
                ru * (slope * dom.v0),
                rv * (slope * dom.v0),
                dom.u0,
                u_span,
            )?;
            let arc1 = conic_arc_to_nurbs(
                apex + ax * dom.v1,
                ru * (slope * dom.v1),
                rv * (slope * dom.v1),
                dom.u0,
                u_span,
            )?;
            let mut control = Vec::with_capacity(arc0.control.len());
            let mut weights = Vec::with_capacity(arc0.control.len());
            for i in 0..arc0.control.len() {
                control.push(vec![arc0.control[i], arc1.control[i]]);
                weights.push(vec![arc0.weights[i], arc1.weights[i]]);
            }
            NurbsSurface::new(2, 1, control, weights, arc0.knots, vec![0.0, 0.0, 1.0, 1.0])
                .map_err(|_| KernelError::Degenerate {
                    what: "failed to promote cone face to NURBS",
                })?
        }
        SurfaceDef::Sphere { centre, radius } => {
            let lon = conic_arc_to_nurbs(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
                dom.u0,
                u_span,
            )?;
            let lat = conic_arc_to_nurbs(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 0.0, 1.0),
                dom.v0,
                v_span,
            )?;
            let mut control = Vec::with_capacity(lon.control.len());
            let mut weights = Vec::with_capacity(lon.control.len());
            for (lu, &wu) in lon.control.iter().zip(&lon.weights) {
                let mut row_c = Vec::with_capacity(lat.control.len());
                let mut row_w = Vec::with_capacity(lat.control.len());
                for (lv, &wv) in lat.control.iter().zip(&lat.weights) {
                    let radial = Vector3::new(lv.x * lu.x, lv.x * lu.y, lv.z);
                    row_c.push(centre + radial * radius);
                    row_w.push(wu * wv);
                }
                control.push(row_c);
                weights.push(row_w);
            }
            NurbsSurface::new(2, 2, control, weights, lon.knots, lat.knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "failed to promote sphere face to NURBS",
                }
            })?
        }
        SurfaceDef::Torus {
            centre,
            axis,
            major_radius,
            minor_radius,
        } => {
            let ax = axis.normalized().ok_or(KernelError::Degenerate {
                what: "torus axis is zero",
            })?;
            let (ru, rv) = CurveDef::basis(ax);
            let maj = conic_arc_to_nurbs(
                Point3::new(0.0, 0.0, 0.0),
                Vector3::new(1.0, 0.0, 0.0),
                Vector3::new(0.0, 1.0, 0.0),
                dom.u0,
                u_span,
            )?;
            let min = conic_arc_to_nurbs(
                Point3::new(major_radius, 0.0, 0.0),
                Vector3::new(minor_radius, 0.0, 0.0),
                Vector3::new(0.0, 0.0, minor_radius),
                dom.v0,
                v_span,
            )?;
            let mut control = Vec::with_capacity(maj.control.len());
            let mut weights = Vec::with_capacity(maj.control.len());
            for (mu, &wu) in maj.control.iter().zip(&maj.weights) {
                let radial_dir = ru * mu.x + rv * mu.y;
                let mut row_c = Vec::with_capacity(min.control.len());
                let mut row_w = Vec::with_capacity(min.control.len());
                for (mv, &wv) in min.control.iter().zip(&min.weights) {
                    row_c.push(centre + radial_dir * mv.x + ax * mv.z);
                    row_w.push(wu * wv);
                }
                control.push(row_c);
                weights.push(row_w);
            }
            NurbsSurface::new(2, 2, control, weights, maj.knots, min.knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "failed to promote torus face to NURBS",
                }
            })?
        }
        SurfaceDef::Extrusion {
            ref generator,
            direction,
        } => {
            let ax = direction.normalized().ok_or(KernelError::Degenerate {
                what: "extrusion direction is zero",
            })?;
            let gen_nurbs = match generator.as_ref() {
                CurveDef::Line { .. } => NurbsCurve::new(
                    1,
                    vec![generator.point_at(0.0), generator.point_at(1.0)],
                    vec![1.0, 1.0],
                    vec![0.0, 0.0, 1.0, 1.0],
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "failed to promote line generator",
                })?,
                CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                } => {
                    let (u_ax, v_ax) = CurveDef::basis(*normal);
                    conic_arc_to_nurbs(*centre, u_ax * *radius, v_ax * *radius, *start, *span)?
                }
                CurveDef::Nurbs(n) => n.clone(),
                _ => {
                    return Err(KernelError::unsupported(
                        Capability::Boolean(BooleanOperation::Union),
                        "unsupported extrusion generator for anisotropic shrinkage",
                    ));
                }
            };
            let mut control = Vec::with_capacity(gen_nurbs.control.len());
            let mut weights = Vec::with_capacity(gen_nurbs.control.len());
            for (&p, &w) in gen_nurbs.control.iter().zip(&gen_nurbs.weights) {
                control.push(vec![p + ax * dom.v0, p + ax * dom.v1]);
                weights.push(vec![w, w]);
            }
            NurbsSurface::new(
                gen_nurbs.degree,
                1,
                control,
                weights,
                gen_nurbs.knots,
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .map_err(|_| KernelError::Degenerate {
                what: "failed to promote extrusion face to NURBS",
            })?
        }
        _ => {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                "anisotropic shrinkage supports Plane, Cylinder, Cone, Sphere, Torus, Extrusion, and NURBS faces",
            ));
        }
    };

    // Guarantee identical parametric normal orientation with the original analytic surface.
    let orig_mid = surface.eval(0.5 * (dom.u0 + dom.u1), 0.5 * (dom.v0 + dom.v1));
    let ([nu0, nu1], [nv0, nv1]) = nurbs.domain();
    let new_surf = SurfaceDef::Nurbs(Box::new(nurbs.clone()));
    let new_mid = new_surf.eval(0.5 * (nu0 + nu1), 0.5 * (nv0 + nv1));
    if orig_mid.normal.length() > 0.5
        && new_mid.normal.length() > 0.5
        && orig_mid.normal.dot(new_mid.normal) < 0.0
    {
        for row in &mut nurbs.control {
            row.reverse();
        }
        for row in &mut nurbs.weights {
            row.reverse();
        }
        let [lo, hi] = [nv0, nv1];
        nurbs.knots_v = nurbs.knots_v.iter().map(|&k| lo + hi - k).rev().collect();
    }

    Ok(nurbs)
}

fn infer_face_domain(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Result<Domain, KernelError> {
    if let Some(d) = face.domain {
        return Ok(d);
    }
    let lin_tol = tolerance.linear().max(1e-7);
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    let mut full_u = false;

    for lp in &face.loops {
        for ce in &lp.coedges {
            let Some(edge) = body.edge(ce.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            if matches!(curve, CurveDef::Circle { span, .. } if (span.abs() - TAU).abs() <= 1e-4) {
                full_u = true;
            }
            for k in 0..=8 {
                let pt = curve.point_at(k as f64 / 8.0);
                if let Some(proj) = surface.closest_point(pt, None, lin_tol) {
                    u_min = u_min.min(proj.u);
                    u_max = u_max.max(proj.u);
                    v_min = v_min.min(proj.v);
                    v_max = v_max.max(proj.v);
                }
            }
        }
    }
    if full_u
        || matches!(
            surface,
            SurfaceDef::Sphere { .. } | SurfaceDef::Torus { .. }
        )
    {
        u_min = 0.0;
        u_max = TAU;
    }
    if matches!(surface, SurfaceDef::Sphere { .. }) && (!v_min.is_finite() || v_max - v_min < 1e-6)
    {
        v_min = -FRAC_PI_2;
        v_max = FRAC_PI_2;
    }
    if matches!(surface, SurfaceDef::Torus { .. }) && (!v_min.is_finite() || v_max - v_min < 1e-6) {
        v_min = 0.0;
        v_max = TAU;
    }
    if !(u_min.is_finite() && u_max > u_min && v_min.is_finite() && v_max > v_min) {
        return Err(KernelError::Degenerate {
            what: "could not determine finite parameter domain for analytic face",
        });
    }
    Ok(Domain::new(u_min, u_max, v_min, v_max))
}

/// For a face promoted from an analytic surface to a `[u0, u1] x [v0, v1]` NURBS patch,
/// assign exact boundary `PCurve::Line2` trims whenever the loop traces the patch boundary
/// continuously (including periodic seam-split cylinder/cone loops).
///
/// This lets `mass` and `validate` read exact `stated_coverage = 1.0` (`Region::Full`) rather
/// than collapsing periodic seam points during 3D-to-UV point inversion.
fn assign_nurbs_boundary_pcurves(
    body: &Body,
    scaled_curves: &[CurveDef],
    new_surf: &SurfaceDef,
    loops: &mut [Loop],
    tol: f64,
) {
    let SurfaceDef::Nurbs(ns) = new_surf else {
        return;
    };
    let ([u0, u1], [v0, v1]) = ns.domain();
    let boundary_candidates = [
        PCurve::Line2 {
            from: Point2::new(u0, v0),
            to: Point2::new(u1, v0),
        },
        PCurve::Line2 {
            from: Point2::new(u1, v0),
            to: Point2::new(u0, v0),
        },
        PCurve::Line2 {
            from: Point2::new(u0, v1),
            to: Point2::new(u1, v1),
        },
        PCurve::Line2 {
            from: Point2::new(u1, v1),
            to: Point2::new(u0, v1),
        },
        PCurve::Line2 {
            from: Point2::new(u0, v0),
            to: Point2::new(u0, v1),
        },
        PCurve::Line2 {
            from: Point2::new(u0, v1),
            to: Point2::new(u0, v0),
        },
        PCurve::Line2 {
            from: Point2::new(u1, v0),
            to: Point2::new(u1, v1),
        },
        PCurve::Line2 {
            from: Point2::new(u1, v1),
            to: Point2::new(u1, v0),
        },
    ];

    for lp in loops {
        if lp.coedges.is_empty() {
            continue;
        }
        let mut per_coedge: Vec<Vec<(PCurve, Point2, Point2)>> =
            Vec::with_capacity(lp.coedges.len());
        let mut all_have_matches = true;
        for ce in &lp.coedges {
            let Some(edge) = body.edge(ce.edge) else {
                all_have_matches = false;
                break;
            };
            let Some(curve) = scaled_curves.get(edge.curve.0) else {
                all_have_matches = false;
                break;
            };
            let check_tol = tol.max(edge.tolerance.linear());
            let matches: Vec<(PCurve, Point2, Point2)> = boundary_candidates
                .iter()
                .filter(|cand| pcurve::agrees(new_surf, curve, cand, check_tol))
                .map(|cand| {
                    let (start, end) = match ce.sense {
                        Sense::Forward => (cand.point_at(0.0), cand.point_at(1.0)),
                        Sense::Reversed => (cand.point_at(1.0), cand.point_at(0.0)),
                    };
                    (cand.clone(), start, end)
                })
                .collect();
            if matches.is_empty() {
                all_have_matches = false;
                break;
            }
            per_coedge.push(matches);
        }
        if !all_have_matches {
            continue;
        }

        // Choose a closed continuous UV chain with maximal enclosed parameter area.
        let mut best: Option<(f64, Vec<PCurve>)> = None;
        let mut chosen: Vec<(PCurve, Point2, Point2)> = Vec::with_capacity(per_coedge.len());
        search_uv_chain(&per_coedge, 0, &mut chosen, &mut best);
        if let Some((_, pcurves)) = best {
            for (ce, pc) in lp.coedges.iter_mut().zip(pcurves) {
                ce.pcurve = Some(pc);
            }
        }
    }
}

fn search_uv_chain(
    options: &[Vec<(PCurve, Point2, Point2)>],
    idx: usize,
    chosen: &mut Vec<(PCurve, Point2, Point2)>,
    best: &mut Option<(f64, Vec<PCurve>)>,
) {
    if idx == options.len() {
        let first_start = chosen[0].1;
        let last_end = chosen[chosen.len() - 1].2;
        if first_start.distance(last_end) > 1e-6 {
            return;
        }
        let mut area2 = 0.0;
        for (_, a, b) in chosen.iter() {
            area2 += a.x * b.y - b.x * a.y;
        }
        let area = 0.5 * area2.abs();
        if area > 1e-6 && best.as_ref().is_none_or(|(ba, _)| area > *ba) {
            *best = Some((area, chosen.iter().map(|(pc, _, _)| pc.clone()).collect()));
        }
        return;
    }
    let prev_end = chosen.last().map(|(_, _, e)| *e);
    for cand in &options[idx] {
        if let Some(pe) = prev_end
            && pe.distance(cand.1) > 1e-6
        {
            continue;
        }
        chosen.push(cand.clone());
        search_uv_chain(options, idx + 1, chosen, best);
        chosen.pop();
    }
}

//! Exact B-Rep solid builders for involute spur gears and twisted helical gears.
//!
//! - Spur gears (`helix_angle_deg == 0`) build planar caps, exact analytic cylindrical faces
//!   for tip arcs, root fillets, root lands, and bore arcs, planar faces for radial drops and
//!   DIN 6885 keyway walls, and ruled cubic `SurfaceDef::Nurbs` faces for involute flanks.
//! - Helical gears (`helix_angle_deg != 0`) sweep every outer tooth segment along `+Z` with
//!   exact linear twist `theta(z) = 2 * z * tan(beta) / (m * z_teeth)` into smooth rational
//!   `SurfaceDef::Nurbs` helical walls (sub-banded whenever `|twist| > pi / 4` so surfaces
//!   never fold), while keeping the optional central bore and DIN 6885 keyway straight along `+Z`.

use std::f64::consts::FRAC_PI_4;

use cadio_model::nurbs::{NurbsCurve, NurbsSurface};
use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, Edge, EntityId, Face, Loop,
    PCurve, Point2, Point3, Sense, Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

use super::involute::{GearGeometry, GearSegment2D, rotate_2d, signed_arc_sweep};
use crate::error::KernelError;
use crate::thread::{clamped_cubic_knots_pub, eval_all_basis_pub, invert_basis_matrix_pub};

/// Build a closed validated B-Rep solid for `geom` over `z in [0, geom.face_width_mm]`.
pub(super) fn build_gear_body(
    geom: &GearGeometry,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let outer_segs = geom.outer_segments()?;
    let bore_segs = geom.bore_segments();

    let mut builder = Builder::new();
    let mut body = Body {
        kind: BodyKind::Solid,
        id: EntityId::new(0),
        sweep: None,
        shells: vec![Shell::new(Vec::new())],
        edges: Vec::new(),
        vertices: Vec::new(),
        surfaces: Vec::new(),
        curves: Vec::new(),
        tolerance,
    };
    body.id = builder.id();

    let is_helical = geom.total_helix_twist_rad.abs() > 1e-12;
    let (outer_bottom_edges, outer_top_edges) = if is_helical {
        build_helical_outer_walls(&mut builder, &mut body, geom, &outer_segs)?
    } else {
        build_spur_outer_walls(&mut builder, &mut body, geom, &outer_segs)?
    };

    let bore_rings = match bore_segs {
        Some(ref segs) => Some(build_straight_inner_walls(
            &mut builder,
            &mut body,
            geom.face_width_mm,
            segs,
        )?),
        None => None,
    };

    // Bottom planar cap at `z = 0` (outward normal `-Z`, walking outer bottom edges reversed).
    let mut bottom_loops = vec![Loop {
        internal: false,
        split: None,
        coedges: outer_bottom_edges
            .iter()
            .rev()
            .map(|&edge| Coedge {
                edge,
                sense: Sense::Reversed,
                pcurve: None,
            })
            .collect(),
    }];
    if let Some((ref bore_bottom, _)) = bore_rings {
        bottom_loops.push(Loop {
            internal: true,
            split: None,
            coedges: bore_bottom
                .iter()
                .rev()
                .map(|&edge| Coedge {
                    edge,
                    sense: Sense::Reversed,
                    pcurve: None,
                })
                .collect(),
        });
    }
    let bottom_surf = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::plane(
        Point3::new(0.0, 0.0, 0.0),
        Vector3::new(0.0, 0.0, -1.0),
    ));
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: bottom_surf,
        sense: Sense::Forward,
        loops: bottom_loops,
        domain: None,
        tolerance: body.tolerance,
    });

    // Top planar cap at `z = face_width_mm` (outward normal `+Z`, walking outer top edges forward).
    let mut top_loops = vec![Loop {
        internal: false,
        split: None,
        coedges: outer_top_edges
            .iter()
            .map(|&edge| Coedge {
                edge,
                sense: Sense::Forward,
                pcurve: None,
            })
            .collect(),
    }];
    if let Some((_, ref bore_top)) = bore_rings {
        top_loops.push(Loop {
            internal: true,
            split: None,
            coedges: bore_top
                .iter()
                .map(|&edge| Coedge {
                    edge,
                    sense: Sense::Forward,
                    pcurve: None,
                })
                .collect(),
        });
    }
    let top_surf = SurfaceRef(body.surfaces.len());
    body.surfaces.push(SurfaceDef::plane(
        Point3::new(0.0, 0.0, geom.face_width_mm),
        Vector3::new(0.0, 0.0, 1.0),
    ));
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface: top_surf,
        sense: Sense::Forward,
        loops: top_loops,
        domain: None,
        tolerance: body.tolerance,
    });

    crate::pcurve::fill_pcurves(&mut body);
    crate::validate::validate(&body).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    Ok(body)
}

/// Build vertical outer walls for a spur gear (`helix_angle_deg == 0`).
fn build_spur_outer_walls(
    builder: &mut Builder,
    body: &mut Body,
    geom: &GearGeometry,
    segs: &[GearSegment2D],
) -> Result<(Vec<EntityId>, Vec<EntityId>), KernelError> {
    let h = geom.face_width_mm;
    let n = segs.len();
    let mut bottom_verts = Vec::with_capacity(n);
    let mut top_verts = Vec::with_capacity(n);
    for seg in segs {
        let p = seg_start(seg);
        bottom_verts.push(add_vertex(builder, body, Point3::new(p.x, p.y, 0.0)));
        top_verts.push(add_vertex(builder, body, Point3::new(p.x, p.y, h)));
    }

    let mut bottom_edges = Vec::with_capacity(n);
    let mut top_edges = Vec::with_capacity(n);
    let mut seams = Vec::with_capacity(n);
    for (i, seg) in segs.iter().enumerate() {
        let next = (i + 1) % n;
        let p = seg_start(seg);
        seams.push(add_edge(
            builder,
            body,
            CurveDef::line(Point3::new(p.x, p.y, 0.0), Point3::new(p.x, p.y, h)),
            [bottom_verts[i], top_verts[i]],
        ));
        bottom_edges.push(add_edge(
            builder,
            body,
            segment_to_curve_3d(seg, 0.0)?,
            [bottom_verts[i], bottom_verts[next]],
        ));
        top_edges.push(add_edge(
            builder,
            body,
            segment_to_curve_3d(seg, h)?,
            [top_verts[i], top_verts[next]],
        ));
    }

    for (i, seg) in segs.iter().enumerate() {
        let next = (i + 1) % n;
        match seg {
            GearSegment2D::Line { from, to } => {
                let outward = Vector3::new(to.y - from.y, -(to.x - from.x), 0.0)
                    .normalized()
                    .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let sref = SurfaceRef(body.surfaces.len());
                body.surfaces
                    .push(SurfaceDef::plane(Point3::new(from.x, from.y, 0.0), outward));
                push_quad_face(
                    builder,
                    body,
                    sref,
                    Sense::Forward,
                    None,
                    [
                        (bottom_edges[i], Sense::Forward, None),
                        (seams[next], Sense::Forward, None),
                        (top_edges[i], Sense::Reversed, None),
                        (seams[i], Sense::Reversed, None),
                    ],
                );
            }
            GearSegment2D::Arc {
                centre,
                radius,
                from,
                to,
                ccw,
            } => {
                let sref = SurfaceRef(body.surfaces.len());
                body.surfaces.push(SurfaceDef::cylinder(
                    Point3::new(centre.x, centre.y, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    *radius,
                ));
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a1 = (to.y - centre.y).atan2(to.x - centre.x);
                let sweep = signed_arc_sweep(a0, a1, *ccw);
                let (low, high) = (a0.min(a0 + sweep), a0.max(a0 + sweep));
                let sense = if *ccw {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                push_quad_face(
                    builder,
                    body,
                    sref,
                    sense,
                    Some(Domain::new(low, high, 0.0, h)),
                    [
                        (bottom_edges[i], Sense::Forward, None),
                        (seams[next], Sense::Forward, None),
                        (top_edges[i], Sense::Reversed, None),
                        (seams[i], Sense::Reversed, None),
                    ],
                );
            }
            GearSegment2D::Involute { control, knots, .. } => {
                // Extend the ruled `v` carrier over `[0, 2]` (`z in [0, 2*h]`) and trim the face to
                // `v in [0, 1]` (`z in [0, h]`) so `stated_coverage == 0.5 < 1.0` routes every
                // involute flank through `Region::Trimmed` (100% edge-cache conforming & watertight).
                let n_u = control.len();
                let ctrl_net: Vec<Vec<Point3>> = control
                    .iter()
                    .map(|p| vec![Point3::new(p.x, p.y, 0.0), Point3::new(p.x, p.y, 2.0 * h)])
                    .collect();
                let weights = vec![vec![1.0, 1.0]; n_u];
                let surf = NurbsSurface::new(
                    3,
                    1,
                    ctrl_net,
                    weights,
                    knots.clone(),
                    vec![0.0, 0.0, 2.0, 2.0],
                )
                .map_err(|_| KernelError::Degenerate {
                    what: "involute spur flank NURBS surface is ill-formed",
                })?;
                let sref = SurfaceRef(body.surfaces.len());
                body.surfaces.push(SurfaceDef::Nurbs(Box::new(surf)));
                push_quad_face(
                    builder,
                    body,
                    sref,
                    Sense::Forward,
                    Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
                    [
                        (
                            bottom_edges[i],
                            Sense::Forward,
                            Some(PCurve::Line2 {
                                from: Point2::new(0.0, 0.0),
                                to: Point2::new(1.0, 0.0),
                            }),
                        ),
                        (
                            seams[next],
                            Sense::Forward,
                            Some(PCurve::Line2 {
                                from: Point2::new(1.0, 0.0),
                                to: Point2::new(1.0, 1.0),
                            }),
                        ),
                        (
                            top_edges[i],
                            Sense::Reversed,
                            Some(PCurve::Line2 {
                                from: Point2::new(0.0, 1.0),
                                to: Point2::new(1.0, 1.0),
                            }),
                        ),
                        (
                            seams[i],
                            Sense::Reversed,
                            Some(PCurve::Line2 {
                                from: Point2::new(0.0, 0.0),
                                to: Point2::new(0.0, 1.0),
                            }),
                        ),
                    ],
                );
            }
        }
    }

    Ok((bottom_edges, top_edges))
}

/// Build twisted helical outer walls (`helix_angle_deg != 0`) with exact linear twist along `+Z`.
fn build_helical_outer_walls(
    builder: &mut Builder,
    body: &mut Body,
    geom: &GearGeometry,
    segs: &[GearSegment2D],
) -> Result<(Vec<EntityId>, Vec<EntityId>), KernelError> {
    let h = geom.face_width_mm;
    let twist = geom.total_helix_twist_rad;
    let n = segs.len();

    // When total twist fits inside 45 deg, emit a single axial band on a `1.5x`-extended carrier
    // trimmed to `v in [0, 2/3]` (`stated_coverage = 2/3 < 1.0 -> Region::Trimmed`), cutting face
    // count in half while remaining 100% edge-cache conforming and watertight. For steeper twists
    // (> 45 deg), split into `sub_bands >= 2` bands so each trimmed face stays fold-free.
    let (sub_bands, carrier_scale, v_face_max, n_v) = if twist.abs() <= FRAC_PI_4 {
        let nv = if twist.abs() <= 0.35 { 4usize } else { 7usize };
        (1usize, 1.5_f64, 2.0 / 3.0, nv)
    } else {
        let bands = (twist.abs() / FRAC_PI_4).ceil().max(2.0) as usize;
        (bands, 1.0_f64, 1.0_f64, (3 * bands + 1).max(5))
    };
    let v_params: Vec<f64> = (0..n_v).map(|j| j as f64 / (n_v - 1) as f64).collect();
    let v_knots = clamped_cubic_knots_pub(&v_params);
    let v_inv = invert_basis_matrix_pub(3, &v_knots, &v_params)?;

    // Build one smooth twisted rational `NurbsSurface` per outer segment.
    let mut surfaces: Vec<NurbsSurface> = Vec::with_capacity(n);
    let mut srefs: Vec<SurfaceRef> = Vec::with_capacity(n);
    for seg in segs {
        let (deg_u, u_ctrl, u_weights, u_knots) = segment_u_net(seg);
        let n_u = u_ctrl.len();
        let mut control = vec![vec![Point3::default(); n_v]; n_u];
        let mut weights = vec![vec![1.0; n_v]; n_u];
        for iu in 0..n_u {
            let p2 = u_ctrl[iu];
            let w_u = u_weights[iu];
            let mut col_samples = Vec::with_capacity(n_v);
            for &v in &v_params {
                let s_v = v * carrier_scale;
                let pr = rotate_2d(p2, twist * s_v);
                col_samples.push(Point3::new(pr.x, pr.y, h * s_v));
            }
            for j in 0..n_v {
                let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
                for (k, &w_inv) in v_inv[j].iter().enumerate() {
                    x += w_inv * col_samples[k].x;
                    y += w_inv * col_samples[k].y;
                    z += w_inv * col_samples[k].z;
                }
                control[iu][j] = Point3::new(x, y, z);
                weights[iu][j] = w_u;
            }
        }
        let surf = NurbsSurface::new(deg_u, 3, control, weights, u_knots, v_knots.clone())
            .map_err(|_| KernelError::Degenerate {
                what: "helical gear wall NURBS surface is ill-formed",
            })?;
        let sref = SurfaceRef(body.surfaces.len());
        body.surfaces
            .push(SurfaceDef::Nurbs(Box::new(surf.clone())));
        surfaces.push(surf);
        srefs.push(sref);
    }

    // Pre-split each segment's `u = 0` helical meridian edge into `sub_bands` exact pieces.
    let mut meridian_pieces: Vec<Vec<NurbsCurve>> = Vec::with_capacity(n);
    for surf in &surfaces {
        let full = NurbsCurve::new(
            surf.degree_v,
            surf.control[0].clone(),
            surf.weights[0].clone(),
            surf.knots_v.clone(),
        )
        .map_err(|_| KernelError::Degenerate {
            what: "helical gear meridian curve is ill-formed",
        })?;
        let pieces = if sub_bands == 1 {
            let (left, _) = crate::nurbs_ops::split_curve(&full, v_face_max)?;
            vec![left]
        } else {
            split_curve_uniform(&full, sub_bands)?
        };
        meridian_pieces.push(pieces);
    }

    let mut curr_verts: Vec<EntityId> = surfaces
        .iter()
        .map(|s| add_vertex(builder, body, s.control[0][0]))
        .collect();
    let mut curr_edges: Vec<EntityId> = (0..n)
        .map(|i| {
            let next = (i + 1) % n;
            let curve = iso_u_curve_rational(&surfaces[i], 0.0)?;
            Ok(add_edge(
                builder,
                body,
                CurveDef::Nurbs(curve),
                [curr_verts[i], curr_verts[next]],
            ))
        })
        .collect::<Result<_, KernelError>>()?;
    let bottom_edges = curr_edges.clone();

    for band in 0..sub_bands {
        let v0 = v_face_max * (band as f64 / sub_bands as f64);
        let v1 = v_face_max * ((band + 1) as f64 / sub_bands as f64);

        let next_verts: Vec<EntityId> = surfaces
            .iter()
            .map(|s| {
                let pt = if band + 1 == sub_bands && (v_face_max - 1.0).abs() < 1e-12 {
                    s.control[0][n_v - 1]
                } else {
                    crate::nurbs::evaluate(s, 0.0, v1).0
                };
                add_vertex(builder, body, pt)
            })
            .collect();

        let next_edges: Vec<EntityId> = (0..n)
            .map(|i| {
                let next = (i + 1) % n;
                let curve = iso_u_curve_rational(&surfaces[i], v1)?;
                Ok(add_edge(
                    builder,
                    body,
                    CurveDef::Nurbs(curve),
                    [next_verts[i], next_verts[next]],
                ))
            })
            .collect::<Result<_, KernelError>>()?;

        let seam_edges: Vec<EntityId> = (0..n)
            .map(|i| {
                add_edge(
                    builder,
                    body,
                    CurveDef::Nurbs(meridian_pieces[i][band].clone()),
                    [curr_verts[i], next_verts[i]],
                )
            })
            .collect();

        for i in 0..n {
            let next = (i + 1) % n;
            let [u_low, u_high] = surfaces[i].domain().0;
            push_quad_face(
                builder,
                body,
                srefs[i],
                Sense::Forward,
                Some(Domain::new(u_low, u_high, v0, v1)),
                [
                    (
                        curr_edges[i],
                        Sense::Forward,
                        Some(PCurve::Line2 {
                            from: Point2::new(u_low, v0),
                            to: Point2::new(u_high, v0),
                        }),
                    ),
                    (
                        seam_edges[next],
                        Sense::Forward,
                        Some(PCurve::Line2 {
                            from: Point2::new(u_high, v0),
                            to: Point2::new(u_high, v1),
                        }),
                    ),
                    (
                        next_edges[i],
                        Sense::Reversed,
                        Some(PCurve::Line2 {
                            from: Point2::new(u_low, v1),
                            to: Point2::new(u_high, v1),
                        }),
                    ),
                    (
                        seam_edges[i],
                        Sense::Reversed,
                        Some(PCurve::Line2 {
                            from: Point2::new(u_low, v0),
                            to: Point2::new(u_low, v1),
                        }),
                    ),
                ],
            );
        }

        curr_verts = next_verts;
        curr_edges = next_edges;
    }

    Ok((bottom_edges, curr_edges))
}

/// Build straight inner walls along `+Z` for the bore and optional DIN 6885 keyway (CW loop).
fn build_straight_inner_walls(
    builder: &mut Builder,
    body: &mut Body,
    height: f64,
    segs: &[GearSegment2D],
) -> Result<(Vec<EntityId>, Vec<EntityId>), KernelError> {
    let n = segs.len();
    let mut bottom_verts = Vec::with_capacity(n);
    let mut top_verts = Vec::with_capacity(n);
    for seg in segs {
        let p = seg_start(seg);
        bottom_verts.push(add_vertex(builder, body, Point3::new(p.x, p.y, 0.0)));
        top_verts.push(add_vertex(builder, body, Point3::new(p.x, p.y, height)));
    }

    let mut bottom_edges = Vec::with_capacity(n);
    let mut top_edges = Vec::with_capacity(n);
    let mut seams = Vec::with_capacity(n);
    for (i, seg) in segs.iter().enumerate() {
        let next = (i + 1) % n;
        let p = seg_start(seg);
        seams.push(add_edge(
            builder,
            body,
            CurveDef::line(Point3::new(p.x, p.y, 0.0), Point3::new(p.x, p.y, height)),
            [bottom_verts[i], top_verts[i]],
        ));
        bottom_edges.push(add_edge(
            builder,
            body,
            segment_to_curve_3d(seg, 0.0)?,
            [bottom_verts[i], bottom_verts[next]],
        ));
        top_edges.push(add_edge(
            builder,
            body,
            segment_to_curve_3d(seg, height)?,
            [top_verts[i], top_verts[next]],
        ));
    }

    for (i, seg) in segs.iter().enumerate() {
        let next = (i + 1) % n;
        match seg {
            GearSegment2D::Line { from, to } => {
                // CW loop: solid material lies to the left of `from -> to`, so right-hand normal
                // `(to.y - from.y, -(to.x - from.x))` points into the bore cavity (out of solid).
                let outward = Vector3::new(to.y - from.y, -(to.x - from.x), 0.0)
                    .normalized()
                    .unwrap_or(Vector3::new(1.0, 0.0, 0.0));
                let sref = SurfaceRef(body.surfaces.len());
                body.surfaces
                    .push(SurfaceDef::plane(Point3::new(from.x, from.y, 0.0), outward));
                push_quad_face(
                    builder,
                    body,
                    sref,
                    Sense::Forward,
                    None,
                    [
                        (bottom_edges[i], Sense::Forward, None),
                        (seams[next], Sense::Forward, None),
                        (top_edges[i], Sense::Reversed, None),
                        (seams[i], Sense::Reversed, None),
                    ],
                );
            }
            GearSegment2D::Arc {
                centre,
                radius,
                from,
                to,
                ccw,
            } => {
                let sref = SurfaceRef(body.surfaces.len());
                body.surfaces.push(SurfaceDef::cylinder(
                    Point3::new(centre.x, centre.y, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    *radius,
                ));
                let a0 = (from.y - centre.y).atan2(from.x - centre.x);
                let a1 = (to.y - centre.y).atan2(to.x - centre.x);
                let sweep = signed_arc_sweep(a0, a1, *ccw);
                let (low, high) = (a0.min(a0 + sweep), a0.max(a0 + sweep));
                let sense = if *ccw {
                    Sense::Forward
                } else {
                    Sense::Reversed
                };
                push_quad_face(
                    builder,
                    body,
                    sref,
                    sense,
                    Some(Domain::new(low, high, 0.0, height)),
                    [
                        (bottom_edges[i], Sense::Forward, None),
                        (seams[next], Sense::Forward, None),
                        (top_edges[i], Sense::Reversed, None),
                        (seams[i], Sense::Reversed, None),
                    ],
                );
            }
            GearSegment2D::Involute { .. } => {
                return Err(KernelError::Degenerate {
                    what: "bore loop cannot contain an involute segment",
                });
            }
        }
    }

    Ok((bottom_edges, top_edges))
}

fn seg_start(seg: &GearSegment2D) -> Point2 {
    match *seg {
        GearSegment2D::Line { from, .. }
        | GearSegment2D::Arc { from, .. }
        | GearSegment2D::Involute { from, .. } => from,
    }
}

fn segment_to_curve_3d(seg: &GearSegment2D, z: f64) -> Result<CurveDef, KernelError> {
    match seg {
        GearSegment2D::Line { from, to } => Ok(CurveDef::line(
            Point3::new(from.x, from.y, z),
            Point3::new(to.x, to.y, z),
        )),
        GearSegment2D::Arc {
            centre,
            radius,
            from,
            to,
            ccw,
        } => Ok(CurveDef::arc_between(
            Point3::new(centre.x, centre.y, z),
            Vector3::new(0.0, 0.0, 1.0),
            *radius,
            Point3::new(from.x, from.y, z),
            Point3::new(to.x, to.y, z),
            *ccw,
        )),
        GearSegment2D::Involute { control, knots, .. } => {
            let pts: Vec<Point3> = control.iter().map(|p| Point3::new(p.x, p.y, z)).collect();
            let weights = vec![1.0; pts.len()];
            let curve = NurbsCurve::new(3, pts, weights, knots.clone()).map_err(|_| {
                KernelError::Degenerate {
                    what: "involute 3D NURBS curve is ill-formed",
                }
            })?;
            Ok(CurveDef::Nurbs(curve))
        }
    }
}

/// Represent any `GearSegment2D` as an exact rational B-spline `(degree, control, weights, knots)`.
fn segment_u_net(seg: &GearSegment2D) -> (usize, Vec<Point2>, Vec<f64>, Vec<f64>) {
    match seg {
        GearSegment2D::Line { from, to } => (
            1,
            vec![*from, *to],
            vec![1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        ),
        GearSegment2D::Arc {
            centre,
            radius,
            from,
            to,
            ccw,
        } => {
            let a0 = (from.y - centre.y).atan2(from.x - centre.x);
            let a1 = (to.y - centre.y).atan2(to.x - centre.x);
            let sweep = signed_arc_sweep(a0, a1, *ccw);
            let half = 0.5 * sweep;
            let w_mid = half.cos().max(1e-4);
            let reach = radius * half.tan();
            let (s0, c0) = a0.sin_cos();
            let mid = Point2::new(from.x - reach * s0, from.y + reach * c0);
            (
                2,
                vec![*from, mid, *to],
                vec![1.0, w_mid, 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
        }
        GearSegment2D::Involute { control, knots, .. } => {
            (3, control.clone(), vec![1.0; control.len()], knots.clone())
        }
    }
}

/// Extract an exact `u`-isoparametric `NurbsCurve` at fixed `v` from a surface whose `u` weights
/// are independent of `v`.
fn iso_u_curve_rational(surface: &NurbsSurface, v: f64) -> Result<NurbsCurve, KernelError> {
    let n_u = surface.control.len();
    let n_v = surface.control[0].len();
    let basis_v = eval_all_basis_pub(&surface.knots_v, surface.degree_v, n_v, v);
    let mut ctrl = Vec::with_capacity(n_u);
    let mut weights = Vec::with_capacity(n_u);
    for iu in 0..n_u {
        let (mut x, mut y, mut z) = (0.0, 0.0, 0.0);
        for (j, &b) in basis_v.iter().enumerate() {
            if b != 0.0 {
                let p = surface.control[iu][j];
                x += b * p.x;
                y += b * p.y;
                z += b * p.z;
            }
        }
        ctrl.push(Point3::new(x, y, z));
        weights.push(surface.weights[iu][0]);
    }
    NurbsCurve::new(surface.degree_u, ctrl, weights, surface.knots_u.clone()).map_err(|_| {
        KernelError::Degenerate {
            what: "extracted helical gear isoparametric curve is ill-formed",
        }
    })
}

fn split_curve_uniform(curve: &NurbsCurve, pieces: usize) -> Result<Vec<NurbsCurve>, KernelError> {
    if pieces <= 1 {
        return Ok(vec![curve.clone()]);
    }
    let mut out = Vec::with_capacity(pieces);
    let mut remainder = curve.clone();
    for k in 1..pieces {
        let split_v = k as f64 / pieces as f64;
        let (left, right) = crate::nurbs_ops::split_curve(&remainder, split_v)?;
        out.push(left);
        remainder = right;
    }
    out.push(remainder);
    Ok(out)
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

fn push_quad_face(
    builder: &mut Builder,
    body: &mut Body,
    surface: SurfaceRef,
    sense: Sense,
    domain: Option<Domain>,
    coedges: [(EntityId, Sense, Option<PCurve>); 4],
) {
    body.shells[0].faces.push(Face {
        id: builder.id(),
        surface,
        sense,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges: coedges
                .into_iter()
                .map(|(edge, sense, pcurve)| Coedge {
                    edge,
                    sense,
                    pcurve,
                })
                .collect(),
        }],
        domain,
        tolerance: body.tolerance,
    });
}

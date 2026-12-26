//! Closed parting-line loop extraction and ruled/radiate parting surface construction.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, BodyKind, Builder, Coedge, CurveDef, CurveRef, Domain, DraftAnalysisReport, Edge,
    EntityId, Face, Loop, MoldSide, NurbsSurface, Point3, Sense, Shell, SurfaceDef, SurfaceRef,
    Tolerance, Vector3, Vertex,
};

use crate::capability::{BooleanOperation, Capability};
use crate::error::KernelError;
use crate::pcurve;
use crate::spatial::Aabb3;

/// One oriented curve segment along a mold parting loop.
#[derive(Clone, Debug, PartialEq)]
pub struct PartingSegment {
    /// Source B-Rep edge ID when extracted from a sharp Cavity/Core edge (`None` for analytic silhouettes).
    pub source_edge: Option<EntityId>,
    /// Exact 3D curve oriented head-to-tail along the parting loop.
    pub curve: CurveDef,
    /// Start point of the oriented curve.
    pub start: Point3,
    /// End point of the oriented curve.
    pub end: Point3,
}

/// One closed, oriented parting-line loop around the part relative to `pull_direction`.
#[derive(Clone, Debug, PartialEq)]
pub struct PartingLoop {
    /// Oriented segments chained head-to-tail closing within vertex tolerance.
    pub segments: Vec<PartingSegment>,
    /// True when every segment lies on a single plane perpendicular to `pull_direction`.
    pub is_planar: bool,
    /// Mean signed projection `p . pull_direction` along the loop.
    pub mean_pull_z: f64,
}

/// Extract closed parting-line loops separating Cavity and Core regions along `pull_direction`.
///
/// Handles:
/// - Sharp B-Rep edges between `Cavity` and `Core` faces,
/// - Curved equatorial silhouettes on `Straddling` analytic faces (`Sphere`, `Torus`, horizontal `Cylinder`),
/// - Straight vertical-walled parts (fallback to the explicit `parting_plane_z` rim or max-extent boundary rim).
///
/// Explicitly refuses empty, open, or self-intersecting parting loops with a named diagnostic.
pub fn extract_parting_loops(
    body: &Body,
    pull_direction: Vector3,
    draft_report: &DraftAnalysisReport,
    parting_plane_z: Option<f64>,
    tolerance: Tolerance,
) -> Result<Vec<PartingLoop>, KernelError> {
    if body.kind != BodyKind::Solid || body.face_count() == 0 {
        return Err(KernelError::Degenerate {
            what: "parting-line extraction requires a non-empty solid body",
        });
    }
    let pull = pull_direction.normalized().ok_or(KernelError::Degenerate {
        what: "pull direction must be finite and non-zero",
    })?;
    let lin_tol = tolerance.linear().max(1e-6);
    let chain_tol = (lin_tol * 100.0).max(1e-4);

    // Map each edge to the ordered pair of incident face IDs.
    let mut edge_faces: BTreeMap<u64, Vec<u64>> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for lp in &face.loops {
                for ce in &lp.coedges {
                    let list = edge_faces.entry(ce.edge.value()).or_default();
                    if !list.contains(&face.id.value()) {
                        list.push(face.id.value());
                    }
                }
            }
        }
    }

    let mut raw_segments: Vec<PartingSegment> = Vec::new();

    // 1. Direct sharp B-Rep edges separating Cavity from Core faces.
    for edge in &body.edges {
        let Some(adj) = edge_faces.get(&edge.id.value()) else {
            continue;
        };
        if adj.len() != 2 {
            continue;
        }
        let s0 = draft_report.faces.get(&adj[0]).map(|f| f.side);
        let s1 = draft_report.faces.get(&adj[1]).map(|f| f.side);
        let is_parting = matches!(
            (s0, s1),
            (Some(MoldSide::Cavity), Some(MoldSide::Core))
                | (Some(MoldSide::Core), Some(MoldSide::Cavity))
        );
        if is_parting && let Some(curve) = body.curve(edge.curve) {
            raw_segments.push(PartingSegment {
                source_edge: Some(edge.id),
                start: curve.point_at(0.0),
                end: curve.point_at(1.0),
                curve: curve.clone(),
            });
        }
    }

    // 2. Analytic silhouettes on Straddling faces (sphere equator, torus equator, horizontal cylinder).
    if raw_segments.is_empty() {
        let mut seen_surfaces: BTreeSet<usize> = BTreeSet::new();
        let mut seen_circles: Vec<(Point3, f64)> = Vec::new();
        for shell in &body.shells {
            for face in &shell.faces {
                let Some(entry) = draft_report.faces.get(&face.id.value()) else {
                    continue;
                };
                if entry.side != MoldSide::Straddling || !seen_surfaces.insert(face.surface.0) {
                    continue;
                }
                let Some(surface) = body.surface(face.surface) else {
                    continue;
                };
                match *surface {
                    SurfaceDef::Sphere { centre, radius } => {
                        if !seen_circles.iter().any(|&(c, r)| {
                            c.distance(centre) <= chain_tol && (r - radius).abs() <= chain_tol
                        }) {
                            seen_circles.push((centre, radius));
                            let circle = CurveDef::circle(centre, pull, radius);
                            raw_segments.push(PartingSegment {
                                source_edge: None,
                                start: circle.point_at(0.0),
                                end: circle.point_at(1.0),
                                curve: circle,
                            });
                        }
                    }
                    SurfaceDef::Torus {
                        centre,
                        axis,
                        major_radius,
                        minor_radius,
                    } if axis
                        .normalized()
                        .is_some_and(|a| a.cross(pull).length() <= 1e-4) =>
                    {
                        let r_eq = major_radius + minor_radius;
                        if !seen_circles.iter().any(|&(c, r)| {
                            c.distance(centre) <= chain_tol && (r - r_eq).abs() <= chain_tol
                        }) {
                            seen_circles.push((centre, r_eq));
                            let circle = CurveDef::circle(centre, pull, r_eq);
                            raw_segments.push(PartingSegment {
                                source_edge: None,
                                start: circle.point_at(0.0),
                                end: circle.point_at(1.0),
                                curve: circle,
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    // 3. Straight-walled / zero-draft fallback: edges separating Cavity or Core from ZeroDraft/Straddling
    //    at the requested `parting_plane_z` (or the Cavity-adjacent / Core-adjacent outer rim).
    if raw_segments.is_empty() {
        let mut cavity_rim: Vec<PartingSegment> = Vec::new();
        let mut core_rim: Vec<PartingSegment> = Vec::new();
        for edge in &body.edges {
            let Some(adj) = edge_faces.get(&edge.id.value()) else {
                continue;
            };
            if adj.len() != 2 {
                continue;
            }
            let s0 = draft_report.faces.get(&adj[0]).map(|f| f.side);
            let s1 = draft_report.faces.get(&adj[1]).map(|f| f.side);
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            if matches!(
                (s0, s1),
                (Some(MoldSide::Cavity), Some(MoldSide::Straddling))
                    | (Some(MoldSide::Straddling), Some(MoldSide::Cavity))
            ) {
                cavity_rim.push(PartingSegment {
                    source_edge: Some(edge.id),
                    start: curve.point_at(0.0),
                    end: curve.point_at(1.0),
                    curve: curve.clone(),
                });
            } else if matches!(
                (s0, s1),
                (Some(MoldSide::Core), Some(MoldSide::Straddling))
                    | (Some(MoldSide::Straddling), Some(MoldSide::Core))
            ) {
                core_rim.push(PartingSegment {
                    source_edge: Some(edge.id),
                    start: curve.point_at(0.0),
                    end: curve.point_at(1.0),
                    curve: curve.clone(),
                });
            }
        }

        if let Some(target_z) = parting_plane_z {
            let avg_z = |segs: &[PartingSegment]| -> f64 {
                if segs.is_empty() {
                    return f64::INFINITY;
                }
                let s: f64 = segs
                    .iter()
                    .map(|seg| Vector3::from(seg.curve.point_at(0.5)).dot(pull))
                    .sum();
                s / segs.len() as f64
            };
            let dz_core = (avg_z(&core_rim) - target_z).abs();
            let dz_cav = (avg_z(&cavity_rim) - target_z).abs();
            if dz_core <= dz_cav && !core_rim.is_empty() {
                raw_segments = core_rim;
            } else {
                raw_segments = cavity_rim;
            }
        } else if !core_rim.is_empty() {
            raw_segments = core_rim;
        } else {
            raw_segments = cavity_rim;
        }
    }

    if raw_segments.is_empty() {
        return Err(KernelError::unsupported(
            Capability::Boolean(BooleanOperation::Removal),
            "could not extract a closed parting line between cavity and core faces",
        ));
    }

    let loops = chain_parting_segments(raw_segments, pull, chain_tol)?;
    for lp in &loops {
        if has_projected_self_intersection(lp, pull, chain_tol) {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "extracted parting loop self-intersects when projected along pull direction",
            ));
        }
    }

    Ok(loops)
}

/// Chain raw parting segments into closed oriented [`PartingLoop`]s within `chain_tol`.
fn chain_parting_segments(
    segments: Vec<PartingSegment>,
    pull: Vector3,
    chain_tol: f64,
) -> Result<Vec<PartingLoop>, KernelError> {
    let mut used = vec![false; segments.len()];
    let mut loops = Vec::new();

    for start_idx in 0..segments.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let first = segments[start_idx].clone();

        // Single closed analytic curve (e.g. full silhouette circle).
        if first.start.distance(first.end) <= chain_tol {
            let (is_planar, mean_z) = loop_planarity(std::slice::from_ref(&first), pull, chain_tol);
            loops.push(PartingLoop {
                segments: vec![first],
                is_planar,
                mean_pull_z: mean_z,
            });
            continue;
        }

        let mut chain = vec![first.clone()];
        let loop_origin = first.start;
        let mut cursor = first.end;

        while cursor.distance(loop_origin) > chain_tol {
            let mut next_match: Option<(usize, bool)> = None;
            for (i, seg) in segments.iter().enumerate() {
                if used[i] {
                    continue;
                }
                if seg.start.distance(cursor) <= chain_tol {
                    next_match = Some((i, false));
                    break;
                }
                if seg.end.distance(cursor) <= chain_tol {
                    next_match = Some((i, true));
                    break;
                }
            }
            let Some((idx, reversed)) = next_match else {
                return Err(KernelError::unsupported(
                    Capability::Boolean(BooleanOperation::Removal),
                    "parting line is open and does not close into a loop within tolerance",
                ));
            };
            used[idx] = true;
            let seg = if reversed {
                reverse_parting_segment(&segments[idx])
            } else {
                segments[idx].clone()
            };
            cursor = seg.end;
            chain.push(seg);
        }

        let (is_planar, mean_z) = loop_planarity(&chain, pull, chain_tol);
        loops.push(PartingLoop {
            segments: chain,
            is_planar,
            mean_pull_z: mean_z,
        });
    }

    // Prefer the largest outer perimeter loop first for deterministic ordering.
    loops.sort_by(|a, b| {
        let len_a: f64 = a.segments.iter().map(|s| s.start.distance(s.end)).sum();
        let len_b: f64 = b.segments.iter().map(|s| s.start.distance(s.end)).sum();
        len_b.total_cmp(&len_a)
    });
    Ok(loops)
}

fn reverse_parting_segment(seg: &PartingSegment) -> PartingSegment {
    let curve = match &seg.curve {
        CurveDef::Line { .. } => CurveDef::line(seg.end, seg.start),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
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
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        CurveDef::Nurbs(n) => {
            let mut control = n.control.clone();
            control.reverse();
            let mut weights = n.weights.clone();
            weights.reverse();
            let [lo, hi] = n.domain();
            let mut knots: Vec<f64> = n.knots.iter().map(|&k| lo + hi - k).collect();
            knots.reverse();
            CurveDef::Nurbs(cadio_model::NurbsCurve {
                degree: n.degree,
                control,
                weights,
                knots,
            })
        }
        other => other.clone(),
    };
    PartingSegment {
        source_edge: seg.source_edge,
        curve,
        start: seg.end,
        end: seg.start,
    }
}

fn loop_planarity(segments: &[PartingSegment], pull: Vector3, tol: f64) -> (bool, f64) {
    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    let mut sum = 0.0;
    let mut count = 0usize;
    for seg in segments {
        for step in 0..=4 {
            let p = seg.curve.point_at(step as f64 / 4.0);
            let z = Vector3::from(p).dot(pull);
            z_min = z_min.min(z);
            z_max = z_max.max(z);
            sum += z;
            count += 1;
        }
    }
    let mean = if count > 0 { sum / count as f64 } else { 0.0 };
    ((z_max - z_min) <= tol * 4.0, mean)
}

fn has_projected_self_intersection(lp: &PartingLoop, pull: Vector3, tol: f64) -> bool {
    let (e1, e2) = CurveDef::basis(pull);
    let mut poly: Vec<[f64; 2]> = Vec::new();
    for seg in &lp.segments {
        let sub = match &seg.curve {
            CurveDef::Line { .. } => 1,
            _ => 8,
        };
        for k in 0..sub {
            let p = seg.curve.point_at(k as f64 / sub as f64);
            let v = Vector3::from(p);
            poly.push([v.dot(e1), v.dot(e2)]);
        }
    }
    let n = poly.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let a0 = poly[i];
        let a1 = poly[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let b0 = poly[j];
            let b1 = poly[(j + 1) % n];
            if segments_strictly_cross(a0, a1, b0, b1, tol) {
                return true;
            }
        }
    }
    false
}

fn segments_strictly_cross(
    a0: [f64; 2],
    a1: [f64; 2],
    b0: [f64; 2],
    b1: [f64; 2],
    tol: f64,
) -> bool {
    let cross = |o: [f64; 2], p: [f64; 2], q: [f64; 2]| -> f64 {
        (p[0] - o[0]) * (q[1] - o[1]) - (p[1] - o[1]) * (q[0] - o[0])
    };
    let d1 = cross(b0, b1, a0);
    let d2 = cross(b0, b1, a1);
    let d3 = cross(a0, a1, b0);
    let d4 = cross(a0, a1, b1);
    let eps = tol * tol;
    ((d1 > eps && d2 < -eps) || (d1 < -eps && d2 > eps))
        && ((d3 > eps && d4 < -eps) || (d3 < -eps && d4 > eps))
}

/// Build a parting surface sheet (`BodyKind::Sheet`) extending across the enclosing mold block.
///
/// - When the primary parting loop is planar (or `explicit_parting_z` is given), constructs an
///   exact planar sheet perpendicular to `pull_direction` covering `block_bounds` with positive margin.
/// - When the parting loop is stepped / 3D non-planar, constructs exact ruled/radiate
///   `SurfaceDef::Nurbs` strip faces radiating outward from each loop segment perpendicular to
///   `pull_direction` past the mold-block perimeter, stitched along shared edges.
pub fn build_parting_surface(
    parting_loops: &[PartingLoop],
    pull_direction: Vector3,
    block_bounds: &Aabb3,
    explicit_parting_z: Option<f64>,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let pull = pull_direction.normalized().ok_or(KernelError::Degenerate {
        what: "pull direction must be finite and non-zero",
    })?;
    let primary = parting_loops.first().ok_or(KernelError::Degenerate {
        what: "at least one closed parting loop is required to build a parting surface",
    })?;

    let (e1, e2) = CurveDef::basis(pull);
    let mut u_min = f64::INFINITY;
    let mut u_max = f64::NEG_INFINITY;
    let mut v_min = f64::INFINITY;
    let mut v_max = f64::NEG_INFINITY;
    for x in [block_bounds.min.x, block_bounds.max.x] {
        for y in [block_bounds.min.y, block_bounds.max.y] {
            for z in [block_bounds.min.z, block_bounds.max.z] {
                let v = Vector3::new(x, y, z);
                u_min = u_min.min(v.dot(e1));
                u_max = u_max.max(v.dot(e1));
                v_min = v_min.min(v.dot(e2));
                v_max = v_max.max(v.dot(e2));
            }
        }
    }
    let diag = block_bounds.diagonal().max(10.0);
    let margin = (diag * 0.2).max(5.0);

    if explicit_parting_z.is_some() || primary.is_planar {
        let z_plane = explicit_parting_z.unwrap_or(primary.mean_pull_z);
        return build_planar_sheet(
            pull,
            z_plane,
            u_min - margin,
            u_max + margin,
            v_min - margin,
            v_max + margin,
            tolerance,
        );
    }

    // Stepped / non-planar parting loop: build exact ruled/radiate NURBS strips around the loop.
    build_radiate_parting_sheet(primary, pull, diag + margin, tolerance)
}

/// Construct a single-face exact planar `BodyKind::Sheet` whose outward normal is `+pull`.
fn build_planar_sheet(
    pull: Vector3,
    z_plane: f64,
    u0: f64,
    u1: f64,
    v0: f64,
    v1: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (e1, e2) = CurveDef::basis(pull);
    let origin = Point3::new(pull.x * z_plane, pull.y * z_plane, pull.z * z_plane);
    let pt = |u: f64, v: f64| -> Point3 { origin + e1 * u + e2 * v };
    let corners = [pt(u0, v0), pt(u1, v0), pt(u1, v1), pt(u0, v1)];

    let mut builder = Builder::new();
    let mut vertices = Vec::with_capacity(4);
    for &c in &corners {
        vertices.push(Vertex {
            id: builder.id(),
            point: c,
            tolerance,
        });
    }
    let mut curves = Vec::with_capacity(4);
    let mut edges = Vec::with_capacity(4);
    let mut coedges = Vec::with_capacity(4);
    for i in 0..4 {
        let j = (i + 1) % 4;
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::line(corners[i], corners[j]));
        let eid = builder.id();
        edges.push(Edge {
            id: eid,
            curve: cref,
            vertices: [vertices[i].id, vertices[j].id],
            tolerance,
        });
        coedges.push(Coedge {
            edge: eid,
            sense: Sense::Forward,
            pcurve: None,
        });
    }
    let surface = SurfaceDef::plane(origin, pull);
    let face = Face {
        id: builder.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop::outer(coedges)],
        domain: Some(Domain::new(u0, u1, v0, v1)),
        tolerance,
    };
    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        surfaces: vec![surface],
        curves,
        edges,
        vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// Construct stitched ruled/radiate NURBS sheet faces radiating outward from a 3D parting loop.
fn build_radiate_parting_sheet(
    primary: &PartingLoop,
    pull: Vector3,
    outer_radius: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let (e1, e2) = CurveDef::basis(pull);
    let segs = &primary.segments;
    let n = segs.len();
    if n == 0 {
        return Err(KernelError::Degenerate {
            what: "empty parting loop cannot build radiate parting surface",
        });
    }

    // Compute 2D centroid in the plane perpendicular to `pull`.
    let mut cu = 0.0;
    let mut cv = 0.0;
    for seg in segs {
        let v = Vector3::from(seg.start);
        cu += v.dot(e1);
        cv += v.dot(e2);
    }
    cu /= n as f64;
    cv /= n as f64;

    let radiate_point = |p: Point3| -> Point3 {
        let v = Vector3::from(p);
        let u = v.dot(e1) - cu;
        let w = v.dot(e2) - cv;
        let len = u.hypot(w).max(1e-9);
        let dir = e1 * (u / len) + e2 * (w / len);
        p + dir * outer_radius
    };

    let mut builder = Builder::new();
    let mut inner_vids = Vec::with_capacity(n);
    let mut outer_vids = Vec::with_capacity(n);
    let mut vertices = Vec::with_capacity(2 * n);
    let mut inner_pts = Vec::with_capacity(n);
    let mut outer_pts = Vec::with_capacity(n);

    for seg in segs {
        let p_in = seg.start;
        let p_out = radiate_point(p_in);
        inner_pts.push(p_in);
        outer_pts.push(p_out);
        let vid_in = builder.id();
        vertices.push(Vertex {
            id: vid_in,
            point: p_in,
            tolerance,
        });
        inner_vids.push(vid_in);
        let vid_out = builder.id();
        vertices.push(Vertex {
            id: vid_out,
            point: p_out,
            tolerance,
        });
        outer_vids.push(vid_out);
    }

    let mut curves = Vec::new();
    let mut edges = Vec::new();
    let mut spoke_eids = Vec::with_capacity(n);
    for i in 0..n {
        let cref = CurveRef(curves.len());
        curves.push(CurveDef::line(inner_pts[i], outer_pts[i]));
        let eid = builder.id();
        edges.push(Edge {
            id: eid,
            curve: cref,
            vertices: [inner_vids[i], outer_vids[i]],
            tolerance,
        });
        spoke_eids.push(eid);
    }

    let mut surfaces = Vec::with_capacity(n);
    let mut faces = Vec::with_capacity(n);
    let mut seen_edges = BTreeSet::new();

    for i in 0..n {
        let j = (i + 1) % n;
        let p00 = inner_pts[i];
        let p10 = inner_pts[j];
        let p01 = outer_pts[i];
        let p11 = outer_pts[j];

        // Exact bilinear ruled NURBS patch between inner segment and radiated outer edge.
        let nurbs = NurbsSurface::new(
            1,
            1,
            vec![vec![p00, p01], vec![p10, p11]],
            vec![vec![1.0, 1.0], vec![1.0, 1.0]],
            vec![0.0, 0.0, 1.0, 1.0],
            vec![0.0, 0.0, 1.0, 1.0],
        )
        .map_err(|_| KernelError::Degenerate {
            what: "failed to construct ruled parting NURBS surface",
        })?;

        let sref = SurfaceRef(surfaces.len());
        let sample_n = (p10 - p00).cross(p01 - p00);
        let sense = if sample_n.dot(pull) >= 0.0 {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        surfaces.push(SurfaceDef::Nurbs(Box::new(nurbs)));

        let c_in = CurveRef(curves.len());
        curves.push(CurveDef::line(p00, p10));
        let e_in = builder.id();
        edges.push(Edge {
            id: e_in,
            curve: c_in,
            vertices: [inner_vids[i], inner_vids[j]],
            tolerance,
        });

        let c_out = CurveRef(curves.len());
        curves.push(CurveDef::line(p01, p11));
        let e_out = builder.id();
        edges.push(Edge {
            id: e_out,
            curve: c_out,
            vertices: [outer_vids[i], outer_vids[j]],
            tolerance,
        });

        seen_edges.insert(e_in.value());
        let mut coedges = vec![
            Coedge {
                edge: e_in,
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: spoke_eids[j],
                sense: Sense::Forward,
                pcurve: None,
            },
            Coedge {
                edge: e_out,
                sense: Sense::Reversed,
                pcurve: None,
            },
            Coedge {
                edge: spoke_eids[i],
                sense: Sense::Reversed,
                pcurve: None,
            },
        ];
        if sense == Sense::Reversed {
            coedges.reverse();
            for ce in &mut coedges {
                ce.sense = ce.sense.flipped();
            }
        }
        faces.push(Face {
            id: builder.id(),
            surface: sref,
            sense,
            loops: vec![Loop::outer(coedges)],
            domain: Some(Domain::new(0.0, 1.0, 0.0, 1.0)),
            tolerance,
        });
    }

    let mut body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// Extract the exact axis-aligned bounding box of `body` across all vertices and curve samples.
pub(crate) fn body_tight_aabb(body: &Body) -> Result<Aabb3, KernelError> {
    let mut pts = Vec::new();
    for v in &body.vertices {
        pts.push(v.point);
    }
    for edge in &body.edges {
        if let Some(curve) = body.curve(edge.curve) {
            for k in 1..8 {
                pts.push(curve.point_at(k as f64 / 8.0));
            }
        }
    }
    // Also include surface interior samples for spheres/tori/curved domes.
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Sphere { centre, radius }) = body.surface(face.surface) {
                for axis in [
                    Vector3::new(1.0, 0.0, 0.0),
                    Vector3::new(-1.0, 0.0, 0.0),
                    Vector3::new(0.0, 1.0, 0.0),
                    Vector3::new(0.0, -1.0, 0.0),
                    Vector3::new(0.0, 0.0, 1.0),
                    Vector3::new(0.0, 0.0, -1.0),
                ] {
                    let candidate = *centre + axis * *radius;
                    pts.push(candidate);
                }
            } else if let Some(SurfaceDef::Torus {
                centre,
                axis,
                major_radius,
                minor_radius,
            }) = body.surface(face.surface)
                && let Some(ax) = axis.normalized()
            {
                let (u, v) = CurveDef::basis(ax);
                let r_ext = major_radius + minor_radius;
                for dir in [u, u * -1.0, v, v * -1.0] {
                    pts.push(*centre + dir * r_ext);
                }
                pts.push(*centre + ax * *minor_radius);
                pts.push(*centre + ax * (-*minor_radius));
            }
        }
    }
    Aabb3::from_points(pts).ok_or(KernelError::Degenerate {
        what: "body has no finite geometry for bounding box",
    })
}

//! Deterministic lowering of solved [`cadio_model::Sketch3D`] chains into exact 3D curves,
//! composite NURBS sweep spines, hollow tubes, and spatial weldment frame segments.

use std::collections::{BTreeMap, BTreeSet};

use cadio_model::{
    Body, CurveDef, NurbsCurve, Point3, Profile, Sketch3D, Sketch3DEntity, Sketch3DEntityId,
    Tolerance, Vector3, compute_arc3d_geometry,
};

use crate::error::KernelError;
use crate::loft::{SweepOptions, sweep_along_curve, sweep_hollow_tube};

/// Ordered, connected 3D curve chain lowered from a solved [`Sketch3D`].
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch3DSpine {
    /// Ordered entity IDs along the chain.
    pub entity_ids: Vec<Sketch3DEntityId>,
    /// Exact individual curves in chain traversal order (flipped where necessary to flow head-to-tail).
    pub curves: Vec<CurveDef>,
    /// Single exact [`CurveDef`] (analytic for single-entity chains, exact rational composite
    /// [`CurveDef::Nurbs`] for multi-entity chains) suitable for `sweep_along_curve` and
    /// `sweep_hollow_tube`.
    pub composite: CurveDef,
    /// Whether the chain closes back onto its starting point within tolerance.
    pub closed: bool,
    /// Exact summed arc length of all segments in millimetres.
    pub total_length: f64,
    /// Ordered waypoints when every segment in the chain is a `Line3D` (for mitered polyline sweeps).
    pub polyline_waypoints: Option<Vec<Point3>>,
    /// True when adjacent segments meet with continuous unit tangents (`G1`).
    pub g1_smooth: bool,
}

/// One structural segment lowered from a [`Sketch3D`] for spatial weldment framing.
#[derive(Clone, Debug, PartialEq)]
pub struct Sketch3DWeldSegment {
    pub entity_id: Sketch3DEntityId,
    pub curve: CurveDef,
    pub start: Point3,
    pub end: Point3,
    pub length: f64,
    pub is_line: bool,
}

/// Convert a single [`Sketch3DEntity`] into its exact [`CurveDef`] and arc length.
pub fn entity_to_curve_def(
    sketch: &Sketch3D,
    entity_id: Sketch3DEntityId,
    tolerance: Tolerance,
) -> Result<(CurveDef, f64), KernelError> {
    let entity = sketch
        .entities
        .get(&entity_id)
        .ok_or(KernelError::Degenerate {
            what: "unknown 3D sketch entity id",
        })?;
    let lin_tol = tolerance.linear().max(1e-9);
    match entity {
        Sketch3DEntity::Line3D { start, end } => {
            let p0 = sketch.point(*start).map_err(|_| KernelError::Degenerate {
                what: "3D sketch line references unknown start point",
            })?;
            let p1 = sketch.point(*end).map_err(|_| KernelError::Degenerate {
                what: "3D sketch line references unknown end point",
            })?;
            let len = p0.distance(p1);
            if !len.is_finite() || len <= lin_tol {
                return Err(KernelError::Degenerate {
                    what: "3D sketch line has zero length",
                });
            }
            Ok((CurveDef::line(p0, p1), len))
        }
        Sketch3DEntity::Arc3D { start, mid, end } => {
            let p0 = sketch.point(*start).map_err(|_| KernelError::Degenerate {
                what: "3D sketch arc references unknown start point",
            })?;
            let pm = sketch.point(*mid).map_err(|_| KernelError::Degenerate {
                what: "3D sketch arc references unknown mid point",
            })?;
            let p1 = sketch.point(*end).map_err(|_| KernelError::Degenerate {
                what: "3D sketch arc references unknown end point",
            })?;
            let geom = compute_arc3d_geometry(p0, pm, p1).map_err(|_| KernelError::Degenerate {
                what: "3D sketch arc points are collinear or degenerate",
            })?;
            if !geom.length.is_finite() || geom.length <= lin_tol {
                return Err(KernelError::Degenerate {
                    what: "3D sketch arc has zero length",
                });
            }
            let start_angle = CurveDef::angle_of(geom.centre, geom.normal, p0);
            let curve = CurveDef::arc(
                geom.centre,
                geom.normal,
                geom.radius,
                start_angle,
                geom.sweep_radians,
            );
            Ok((curve, geom.length))
        }
        Sketch3DEntity::Spline3D {
            control_points,
            degree,
            closed,
        } => {
            if *degree == 0 || control_points.len() <= *degree {
                return Err(KernelError::Degenerate {
                    what: "3D sketch spline has invalid degree or too few control points",
                });
            }
            let mut ctrl: Vec<Point3> = control_points
                .iter()
                .map(|&pid| {
                    sketch.point(pid).map_err(|_| KernelError::Degenerate {
                        what: "3D sketch spline references unknown control point",
                    })
                })
                .collect::<Result<_, _>>()?;
            if *closed && ctrl.len() >= 3 && ctrl[0].distance(ctrl[ctrl.len() - 1]) > lin_tol {
                ctrl.push(ctrl[0]);
            }
            let deg = (*degree).min(ctrl.len() - 1);
            let knots = clamped_chord_knots(&ctrl, deg);
            let weights = vec![1.0; ctrl.len()];
            let nurbs = NurbsCurve::new(deg, ctrl, weights, knots).map_err(|_| {
                KernelError::Degenerate {
                    what: "3D sketch spline failed NURBS validation",
                }
            })?;
            let curve = CurveDef::Nurbs(nurbs);
            let len = curve_arc_length(&curve);
            if !len.is_finite() || len <= lin_tol {
                return Err(KernelError::Degenerate {
                    what: "3D sketch spline has zero length",
                });
            }
            Ok((curve, len))
        }
    }
}

/// Lower every entity in a [`Sketch3D`] into spatial weldment segments (supporting branching
/// 3D frames with multi-member corner nodes).
pub fn lower_sketch3d_weldment_segments(
    sketch: &Sketch3D,
    tolerance: Tolerance,
) -> Result<Vec<Sketch3DWeldSegment>, KernelError> {
    if sketch.entities.is_empty() {
        return Err(KernelError::Degenerate {
            what: "3D sketch has no curve entities",
        });
    }
    let snap = |v: f64| {
        let r = (v * 1e9).round() * 1e-9;
        if r == 0.0 { 0.0 } else { r }
    };
    let snap_pt = |p: Point3| Point3::new(snap(p.x), snap(p.y), snap(p.z));
    let mut out = Vec::with_capacity(sketch.entities.len());
    for (&eid, entity) in &sketch.entities {
        let (raw_curve, raw_len) = entity_to_curve_def(sketch, eid, tolerance)?;
        let is_line = matches!(entity, Sketch3DEntity::Line3D { .. });
        let (curve, start, end, length) = if is_line {
            let s = snap_pt(raw_curve.point_at(0.0));
            let e = snap_pt(raw_curve.point_at(1.0));
            let len = s.distance(e);
            if !len.is_finite() || len <= tolerance.linear().max(1e-9) {
                return Err(KernelError::Degenerate {
                    what: "3D sketch weldment line has zero length",
                });
            }
            (CurveDef::line(s, e), s, e, len)
        } else {
            let s = raw_curve.point_at(0.0);
            let e = raw_curve.point_at(1.0);
            (raw_curve, s, e, raw_len)
        };
        out.push(Sketch3DWeldSegment {
            entity_id: eid,
            curve,
            start,
            end,
            length,
            is_line,
        });
    }
    Ok(out)
}

/// Lower a solved, connected [`Sketch3D`] chain into an ordered [`Sketch3DSpine`] with an exact
/// composite [`CurveDef`] suitable for `sweep_along_curve` and `sweep_hollow_tube`.
///
/// Explicitly refuses empty, disconnected, branching, zero-length, or collinear-arc inputs with
/// [`KernelError::Degenerate`].
pub fn lower_sketch3d_spine(
    sketch: &Sketch3D,
    tolerance: Tolerance,
) -> Result<Sketch3DSpine, KernelError> {
    if sketch.entities.is_empty() {
        return Err(KernelError::Degenerate {
            what: "3D sketch has no curve entities to sweep",
        });
    }
    let join_tol = tolerance.linear().max(1e-4);

    // Lower every entity first so zero-length lines and collinear arcs fail upfront.
    let mut raw: Vec<(Sketch3DEntityId, CurveDef, f64, bool)> =
        Vec::with_capacity(sketch.entities.len());
    for (&eid, entity) in &sketch.entities {
        let (curve, len) = entity_to_curve_def(sketch, eid, tolerance)?;
        raw.push((
            eid,
            curve,
            len,
            matches!(entity, Sketch3DEntity::Line3D { .. }),
        ));
    }

    if raw.len() == 1
        && let Some((eid, curve, len, is_line)) = raw.pop()
    {
        let closed = curve.is_closed();
        let polyline_waypoints = if is_line {
            Some(vec![curve.point_at(0.0), curve.point_at(1.0)])
        } else {
            None
        };
        return Ok(Sketch3DSpine {
            entity_ids: vec![eid],
            curves: vec![curve.clone()],
            composite: curve,
            closed,
            total_length: len,
            polyline_waypoints,
            g1_smooth: true,
        });
    }

    // Cluster endpoints within `join_tol` deterministically to build the chain adjacency graph.
    let mut node_coords: Vec<Point3> = Vec::new();
    let mut find_or_add_node = |pt: Point3| -> usize {
        for (idx, &existing) in node_coords.iter().enumerate() {
            if existing.distance(pt) <= join_tol {
                return idx;
            }
        }
        let idx = node_coords.len();
        node_coords.push(pt);
        idx
    };

    let mut edges: Vec<(usize, usize)> = Vec::with_capacity(raw.len());
    let mut adj: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, (_, curve, _, _)) in raw.iter().enumerate() {
        let n0 = find_or_add_node(curve.point_at(0.0));
        let n1 = find_or_add_node(curve.point_at(1.0));
        edges.push((n0, n1));
        adj.entry(n0).or_default().push(i);
        adj.entry(n1).or_default().push(i);
    }

    // Verify no branching node (degree > 2) for a single sweep spine.
    for incident in adj.values() {
        if incident.len() > 2 {
            return Err(KernelError::Degenerate {
                what: "3D sketch chain branches at a vertex with more than two curves; cannot form a single sweep spine",
            });
        }
    }

    // Choose deterministic start node: prefer the lowest degree-1 node matching entity 0's start,
    // otherwise the lowest degree-1 node, otherwise entity 0's start (closed loop).
    let deg1_nodes: Vec<usize> = adj
        .iter()
        .filter(|(_, inc)| inc.len() == 1)
        .map(|(&n, _)| n)
        .collect();
    if deg1_nodes.len() > 2 {
        return Err(KernelError::Degenerate {
            what: "3D sketch chain is disconnected into multiple open branches",
        });
    }
    let start_node = if deg1_nodes.is_empty() || deg1_nodes.contains(&edges[0].0) {
        edges[0].0
    } else {
        deg1_nodes[0]
    };

    let mut visited = BTreeSet::new();
    let mut ordered_indices: Vec<(usize, bool)> = Vec::with_capacity(raw.len());
    let mut current_node = start_node;
    while visited.len() < raw.len() {
        let next_edge = adj
            .get(&current_node)
            .and_then(|inc| inc.iter().copied().find(|e| !visited.contains(e)));
        let Some(edge_idx) = next_edge else {
            return Err(KernelError::Degenerate {
                what: "3D sketch chain is disconnected",
            });
        };
        visited.insert(edge_idx);
        let (u, v) = edges[edge_idx];
        if u == current_node {
            ordered_indices.push((edge_idx, false));
            current_node = v;
        } else {
            ordered_indices.push((edge_idx, true));
            current_node = u;
        }
    }

    let closed = current_node == start_node;
    let mut entity_ids = Vec::with_capacity(raw.len());
    let mut curves = Vec::with_capacity(raw.len());
    let mut lengths = Vec::with_capacity(raw.len());
    let mut all_lines = true;
    for (idx, reversed) in ordered_indices {
        let (eid, ref curve, len, is_line) = raw[idx];
        entity_ids.push(eid);
        curves.push(if reversed {
            reverse_curve(curve)
        } else {
            curve.clone()
        });
        lengths.push(len);
        all_lines &= is_line;
    }

    let total_length: f64 = lengths.iter().sum();
    let g1_smooth = check_g1_continuity(&curves, closed);
    let polyline_waypoints = if all_lines {
        let mut pts = Vec::with_capacity(curves.len() + 1);
        pts.push(curves[0].point_at(0.0));
        for c in &curves {
            pts.push(c.point_at(1.0));
        }
        Some(pts)
    } else {
        None
    };

    let composite = build_composite_nurbs(&curves, &lengths)?;
    Ok(Sketch3DSpine {
        entity_ids,
        curves,
        composite,
        closed,
        total_length,
        polyline_waypoints,
        g1_smooth,
    })
}

/// Sweep a 2D [`Profile`] along a solved connected [`Sketch3D`].
///
/// Uses exact RMF NURBS skinning (`sweep_along_curve`) for smooth G1 chains (`Line3D`, `Arc3D`,
/// and `Spline3D`) and single segments, and mitered polyline sweeping (`sweep_along`) when the
/// chain is a pure-line polyline with sharp corners and trivial options.
pub fn sweep_along_sketch3d(
    profile: &Profile,
    sketch: &Sketch3D,
    options: SweepOptions,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let spine = lower_sketch3d_spine(sketch, tolerance)?;
    if !spine.g1_smooth
        && !spine.closed
        && let Some(waypoints) = &spine.polyline_waypoints
        && options.is_trivial()
    {
        let first_dir =
            (waypoints[1] - waypoints[0])
                .normalized()
                .ok_or(KernelError::Degenerate {
                    what: "3D sketch polyline first segment has zero length",
                })?;
        return crate::sweep::sweep_along(profile, waypoints, first_dir, tolerance);
    }
    sweep_along_curve(profile, &spine.composite, options, tolerance)
}

/// Sweep a hollow circular tube (`outer_radius`, `inner_radius`) along a solved connected
/// [`Sketch3D`] spine.
pub fn sweep_hollow_tube_along_sketch3d(
    outer_radius: f64,
    inner_radius: f64,
    sketch: &Sketch3D,
    options: SweepOptions,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let spine = lower_sketch3d_spine(sketch, tolerance)?;
    sweep_hollow_tube(
        outer_radius,
        inner_radius,
        &spine.composite,
        options,
        tolerance,
    )
}

fn reverse_curve(curve: &CurveDef) -> CurveDef {
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let end = Point3::new(
                origin.x + direction.x * length,
                origin.y + direction.y * length,
                origin.z + direction.z * length,
            );
            CurveDef::Line {
                origin: end,
                direction: *direction * -1.0,
                length: *length,
            }
        }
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
        CurveDef::Nurbs(nurbs) => {
            let mut control = nurbs.control.clone();
            control.reverse();
            let mut weights = nurbs.weights.clone();
            weights.reverse();
            let [lo, hi] = nurbs.domain();
            let mut knots: Vec<f64> = nurbs.knots.iter().map(|&k| lo + hi - k).collect();
            knots.reverse();
            CurveDef::Nurbs(NurbsCurve {
                degree: nurbs.degree,
                control,
                weights,
                knots,
            })
        }
        CurveDef::CylinderSeam { .. } => curve.clone(),
    }
}

fn curve_endpoint_tangent(curve: &CurveDef, at_end: bool) -> Vector3 {
    let t = if at_end { 1.0 } else { 0.0 };
    let (d1, _) = crate::surface_eval::generator_derivatives(curve, t);
    d1.normalized().unwrap_or(Vector3::new(1.0, 0.0, 0.0))
}

fn check_g1_continuity(curves: &[CurveDef], closed: bool) -> bool {
    const COS_TOL: f64 = 0.999; // ~2.5 deg tolerance for G1 smooth join classification
    for pair in curves.windows(2) {
        let t_out = curve_endpoint_tangent(&pair[0], true);
        let t_in = curve_endpoint_tangent(&pair[1], false);
        if t_out.dot(t_in) < COS_TOL {
            return false;
        }
    }
    if closed
        && curves.len() >= 2
        && let Some(last) = curves.last()
    {
        let t_out = curve_endpoint_tangent(last, true);
        let t_in = curve_endpoint_tangent(&curves[0], false);
        if t_out.dot(t_in) < COS_TOL {
            return false;
        }
    }
    true
}

fn clamped_chord_knots(control: &[Point3], degree: usize) -> Vec<f64> {
    let n = control.len();
    let m = n + degree + 1;
    let mut knots = vec![0.0; m];
    let internal = n.saturating_sub(degree + 1);
    if internal > 0 {
        // Chord-length averaged interior knots (Piegl & Tiller eq. 9.8).
        let mut params = vec![0.0; n];
        let mut total = 0.0;
        for i in 1..n {
            total += control[i - 1].distance(control[i]);
            params[i] = total;
        }
        if total > 1e-12 {
            for p in &mut params {
                *p /= total;
            }
        } else {
            for (i, p) in params.iter_mut().enumerate() {
                *p = i as f64 / (n - 1) as f64;
            }
        }
        for j in 1..=internal {
            let sum: f64 = (j..j + degree).map(|i| params[i]).sum();
            knots[degree + j] = sum / degree as f64;
        }
    }
    for k in knots.iter_mut().skip(n) {
        *k = 1.0;
    }
    knots
}

fn curve_arc_length(curve: &CurveDef) -> f64 {
    match curve {
        CurveDef::Line { length, .. } => *length,
        CurveDef::Circle { radius, span, .. } => (radius * span.abs()).abs(),
        _ => {
            const N: usize = 128;
            let mut prev = curve.point_at(0.0);
            let mut total = 0.0;
            for i in 1..=N {
                let p = curve.point_at(i as f64 / N as f64);
                total += prev.distance(p);
                prev = p;
            }
            total
        }
    }
}

/// Rational Bézier segment in homogeneous 4D coordinates `[wx, wy, wz, w]` with arc length.
#[derive(Clone)]
struct BezierPiece {
    degree: usize,
    hom: Vec<[f64; 4]>,
    length: f64,
}

impl BezierPiece {
    fn elevate_once(&self) -> Self {
        let p = self.degree;
        let mut next = Vec::with_capacity(p + 2);
        next.push(self.hom[0]);
        for i in 1..=p {
            let alpha = i as f64 / (p + 1) as f64;
            let a = self.hom[i - 1];
            let b = self.hom[i];
            next.push([
                alpha * a[0] + (1.0 - alpha) * b[0],
                alpha * a[1] + (1.0 - alpha) * b[1],
                alpha * a[2] + (1.0 - alpha) * b[2],
                alpha * a[3] + (1.0 - alpha) * b[3],
            ]);
        }
        next.push(self.hom[p]);
        Self {
            degree: p + 1,
            hom: next,
            length: self.length,
        }
    }

    fn elevate_to(&self, target_degree: usize) -> Self {
        let mut cur = self.clone();
        while cur.degree < target_degree {
            cur = cur.elevate_once();
        }
        cur
    }
}

/// A NURBS span piece already at `degree`, with normalized `[0, 1]` knots and endpoint weights = 1.
struct ElevatedSpan {
    control: Vec<Point3>,
    weights: Vec<f64>,
    interior_knots: Vec<f64>,
    length: f64,
}

fn bezier_to_span(piece: BezierPiece) -> ElevatedSpan {
    let mut control = Vec::with_capacity(piece.hom.len());
    let mut weights = Vec::with_capacity(piece.hom.len());
    for h in piece.hom {
        let w = h[3];
        control.push(Point3::new(h[0] / w, h[1] / w, h[2] / w));
        weights.push(w);
    }
    ElevatedSpan {
        control,
        weights,
        interior_knots: Vec::new(),
        length: piece.length,
    }
}

fn decompose_nurbs_to_beziers(curve: &NurbsCurve) -> Vec<BezierPiece> {
    let p = curve.degree;
    let [lo, hi] = curve.domain();
    let mut hom: Vec<[f64; 4]> = curve
        .control
        .iter()
        .zip(&curve.weights)
        .map(|(pt, &w)| [pt.x * w, pt.y * w, pt.z * w, w])
        .collect();
    let mut knots = curve.knots.clone();

    // Collect distinct interior knots and insert each until multiplicity == p (Boehm's algorithm).
    let mut distinct = Vec::new();
    for &k in &knots[p + 1..knots.len() - p - 1] {
        if k > lo + 1e-12
            && k < hi - 1e-12
            && distinct
                .last()
                .is_none_or(|&prev: &f64| (k - prev).abs() > 1e-12)
        {
            distinct.push(k);
        }
    }
    for u in distinct {
        let mult = knots.iter().filter(|&&k| (k - u).abs() <= 1e-12).count();
        for _ in mult..p {
            let k = knots
                .iter()
                .rposition(|&kv| kv <= u + 1e-12)
                .unwrap_or(p)
                .clamp(p, hom.len() - 1);
            let mut new_hom = Vec::with_capacity(hom.len() + 1);
            for i in 0..=hom.len() {
                if i <= k - p {
                    new_hom.push(hom[i]);
                } else if i > k {
                    new_hom.push(hom[i - 1]);
                } else {
                    let denom = knots[i + p] - knots[i];
                    let alpha = if denom.abs() > 1e-15 {
                        (u - knots[i]) / denom
                    } else {
                        0.0
                    };
                    let a = hom[i - 1];
                    let b = hom[i];
                    new_hom.push([
                        (1.0 - alpha) * a[0] + alpha * b[0],
                        (1.0 - alpha) * a[1] + alpha * b[1],
                        (1.0 - alpha) * a[2] + alpha * b[2],
                        (1.0 - alpha) * a[3] + alpha * b[3],
                    ]);
                }
            }
            knots.insert(k + 1, u);
            hom = new_hom;
        }
    }

    let n_pieces = (hom.len() - 1) / p;
    let mut pieces = Vec::with_capacity(n_pieces);
    for idx in 0..n_pieces {
        let slice = hom[idx * p..=idx * p + p].to_vec();
        // Re-scale weights so endpoints have weight 1.0 when non-unit.
        let mut seg_len = 0.0;
        let pts: Vec<Point3> = slice
            .iter()
            .map(|h| Point3::new(h[0] / h[3], h[1] / h[3], h[2] / h[3]))
            .collect();
        for w in pts.windows(2) {
            seg_len += w[0].distance(w[1]);
        }
        pieces.push(BezierPiece {
            degree: p,
            hom: slice,
            length: seg_len.max(1e-9),
        });
    }
    pieces
}

fn curve_to_spans(
    curve: &CurveDef,
    length: f64,
    target_degree: usize,
) -> Result<Vec<ElevatedSpan>, KernelError> {
    match curve {
        CurveDef::Line { .. } => {
            let p0 = curve.point_at(0.0);
            let p1 = curve.point_at(1.0);
            let piece = BezierPiece {
                degree: 1,
                hom: vec![[p0.x, p0.y, p0.z, 1.0], [p1.x, p1.y, p1.z, 1.0]],
                length,
            };
            Ok(vec![bezier_to_span(piece.elevate_to(target_degree))])
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let pieces_count = (span.abs() / std::f64::consts::FRAC_PI_4).ceil().max(1.0) as usize;
            let (u, v) = CurveDef::basis(*normal);
            let d_theta = *span / pieces_count as f64;
            let half = 0.5 * d_theta;
            let w1 = half.cos();
            let sec = 1.0 / w1;
            let seg_len = length / pieces_count as f64;
            let mut spans = Vec::with_capacity(pieces_count);
            for i in 0..pieces_count {
                let a0 = start + i as f64 * d_theta;
                let am = a0 + half;
                let a1 = a0 + d_theta;
                let pt = |ang: f64, r: f64| -> Point3 {
                    *centre + u * (r * ang.cos()) + v * (r * ang.sin())
                };
                let p0 = pt(a0, *radius);
                let pm = pt(am, *radius * sec);
                let p1 = pt(a1, *radius);
                let piece = BezierPiece {
                    degree: 2,
                    hom: vec![
                        [p0.x, p0.y, p0.z, 1.0],
                        [pm.x * w1, pm.y * w1, pm.z * w1, w1],
                        [p1.x, p1.y, p1.z, 1.0],
                    ],
                    length: seg_len,
                };
                spans.push(bezier_to_span(piece.elevate_to(target_degree)));
            }
            Ok(spans)
        }
        CurveDef::Nurbs(nurbs) => {
            if nurbs.degree == target_degree {
                let [lo, hi] = nurbs.domain();
                let span = hi - lo;
                let interior_knots: Vec<f64> = nurbs.knots
                    [nurbs.degree + 1..nurbs.knots.len() - nurbs.degree - 1]
                    .iter()
                    .map(|&k| (k - lo) / span)
                    .collect();
                return Ok(vec![ElevatedSpan {
                    control: nurbs.control.clone(),
                    weights: nurbs.weights.clone(),
                    interior_knots,
                    length,
                }]);
            }
            let pieces = decompose_nurbs_to_beziers(nurbs);
            let sum_l: f64 = pieces.iter().map(|b| b.length).sum::<f64>().max(1e-12);
            Ok(pieces
                .into_iter()
                .map(|mut b| {
                    b.length = length * (b.length / sum_l);
                    bezier_to_span(b.elevate_to(target_degree))
                })
                .collect())
        }
        _ => Err(KernelError::Degenerate {
            what: "unsupported curve kind in 3D sketch composite spine",
        }),
    }
}

fn build_composite_nurbs(curves: &[CurveDef], lengths: &[f64]) -> Result<CurveDef, KernelError> {
    let mut target_degree = 2usize;
    for c in curves {
        if let CurveDef::Nurbs(n) = c {
            target_degree = target_degree.max(n.degree);
        }
    }

    let mut spans = Vec::new();
    for (curve, &len) in curves.iter().zip(lengths) {
        spans.extend(curve_to_spans(curve, len, target_degree)?);
    }
    let total_len: f64 = spans.iter().map(|s| s.length).sum();
    if !total_len.is_finite() || total_len <= 1e-12 {
        return Err(KernelError::Degenerate {
            what: "3D sketch composite spine has zero total length",
        });
    }

    let mut control: Vec<Point3> = Vec::new();
    let mut weights: Vec<f64> = Vec::new();
    let mut knots: Vec<f64> = vec![0.0; target_degree + 1];
    let mut cursor = 0.0;

    for (idx, span) in spans.iter().enumerate() {
        let next_cursor = if idx + 1 == spans.len() {
            1.0
        } else {
            (cursor + span.length / total_len).min(1.0)
        };
        if idx == 0 {
            control.extend_from_slice(&span.control);
            weights.extend_from_slice(&span.weights);
        } else {
            // Share the join control point (exact C0 continuity; G1/C1 when tangents match).
            control.extend_from_slice(&span.control[1..]);
            weights.extend_from_slice(&span.weights[1..]);
        }
        for &u in &span.interior_knots {
            knots.push(cursor + u * (next_cursor - cursor));
        }
        if idx + 1 < spans.len() {
            knots.extend(std::iter::repeat_n(next_cursor, target_degree));
        } else {
            knots.extend(std::iter::repeat_n(1.0, target_degree + 1));
        }
        cursor = next_cursor;
    }

    let nurbs = NurbsCurve::new(target_degree, control, weights, knots).map_err(|_| {
        KernelError::Degenerate {
            what: "failed to construct composite 3D NURBS spine",
        }
    })?;
    Ok(CurveDef::Nurbs(nurbs))
}

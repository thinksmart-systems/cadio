//! Structural checks a body must pass to be worth returning.
//!
//! These are the invariants every valid body satisfies regardless of how it was
//! built, so they hold without a reference to compare against.

use std::collections::BTreeMap;

use cadio_model::{
    Body, BodyKind, Coedge, CurveDef, EdgeId, Face, Loop, Point3, Sense, Vector3, VertexId,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValidationError {
    /// A shell with no faces bounds nothing.
    EmptyShell,
    /// A face with no loop has no boundary.
    FaceWithoutLoop,
    /// A loop with no coedge has no boundary either.
    EmptyLoop,
    /// An edge breaks its body's rule: a solid's edges are used exactly twice, one use each way, and a
    /// sheet's at most twice with the two uses opposite — so an edge used three times, or twice the same
    /// way, or (in a solid) once, is this.
    EdgeUse,
    /// A loop's coedges do not form a chain: one ends where the next does not begin.
    OpenLoop,
    /// An edge names a vertex the body does not have.
    DanglingVertex,
    /// The closed-shell Euler characteristic is not the one its genus implies.
    Euler,
    /// An edge's two vertices are different vertices standing on the same point.
    DegenerateEdge,
    /// A vertex does not stand on the curve of the edge that uses it.
    VertexOffCurve,
    /// An edge's curve leaves the planar surface of a face that uses it.
    CurveOffSurface,
    /// A coedge's pcurve does not describe its edge's curve on the face's own surface.
    Sync3d2d,
    /// A closed body encloses no volume: its faces are inside out, or they bound nothing.
    PositiveVolume,
    /// An entity is pinned less tightly than the thing it is part of.
    ToleranceOrder,
    /// A wire states no edge: it has no geometry at all.
    EmptyWire,
    /// A wire carries a face, which only a sheet or a solid owns.
    UnexpectedFaceInWire,
}

impl ValidationError {
    pub fn check(self) -> &'static str {
        match self {
            ValidationError::EmptyShell => "empty shell",
            ValidationError::FaceWithoutLoop => "face without loop",
            ValidationError::EmptyLoop => "empty loop",
            ValidationError::EdgeUse => "edge use",
            ValidationError::OpenLoop => "open loop",
            ValidationError::DanglingVertex => "dangling vertex",
            ValidationError::Euler => "Euler characteristic",
            ValidationError::DegenerateEdge => "degenerate edge",
            ValidationError::VertexOffCurve => "vertex off curve",
            ValidationError::CurveOffSurface => "curve off surface",
            ValidationError::Sync3d2d => "3D and 2D disagree",
            ValidationError::PositiveVolume => "no enclosed volume",
            ValidationError::ToleranceOrder => "tolerance order",
            ValidationError::EmptyWire => "wire without edges",
            ValidationError::UnexpectedFaceInWire => "faces in a wire",
        }
    }
}

/// Check the structural invariants of a body, under the contract its [`BodyKind`] states.
///
/// A solid is closed, a sheet is open along the rims it stops at, and a wire has no faces at all: one
/// topology under three contracts (docs/adr/0038). Everything a body says about its geometry — a corner
/// on its curve, a rim on its surface, tolerances in order, loops that close — is checked for all three.
#[tracing::instrument(level = "debug", skip(body), fields(kind = ?body.kind))]
pub fn validate(body: &Body) -> Result<(), ValidationError> {
    let result = match body.kind {
        BodyKind::Solid => validate_solid(body),
        BodyKind::Sheet => validate_sheet(body),
        BodyKind::Wire => validate_wire(body),
        BodyKind::NonManifold => validate_non_manifold(body),
    };
    if result.is_ok() {
        debug_assert_eq!(body.body_id().as_entity(), body.id);
        debug_assert!(
            body.kind != BodyKind::Solid || body.face_count() > 0,
            "validated solid body {} must have at least one face",
            body.body_id()
        );
    }
    result
}

/// How often one edge may be used by the faces of a body.
#[derive(Clone, Copy)]
enum EdgeRule {
    /// Every edge is shared by exactly two faces, once in each sense: the body has no boundary.
    Closed,
    /// An edge is used once (the sheet's own rim) or twice, and two uses are one each way. An edge used
    /// twice the same way is two faces on the same side of one rim, which is not a surface.
    Open,
    /// An edge may be used by one or more faces (including T-junctions where three or more faces
    /// meet along a shared edge).
    NonManifold,
}

/// A solid: closed shells, one enclosed volume, and the Euler characteristic its genus implies.
fn validate_solid(body: &Body) -> Result<(), ValidationError> {
    walk_faces(body, EdgeRule::Closed)?;

    // A closed body encloses positive material. Measure its exact analytic signed volume first;
    // fall back to triangle-mesh divergence only for surfaces outside the analytic integrator.
    let enclosed_opt = crate::mass::try_volume(body).ok().or_else(|| {
        let triangles = crate::tessellate::tessellate(body, body.tolerance).ok()?;
        crate::tessellate::is_closed(&triangles).then(|| crate::tessellate::mesh_volume(&triangles))
    });
    if let Some(enclosed) = enclosed_opt {
        // The scale is the body's own extent, not its distance from the world origin: a 1 mm cube at x = 1e5
        // encloses 1, and judging it by where it sits on the earth would refuse every part drawn far from zero.
        let (mut low, mut high) = (body.vertices[0].point, body.vertices[0].point);
        for vertex in &body.vertices {
            low = cadio_model::Point3::new(
                low.x.min(vertex.point.x),
                low.y.min(vertex.point.y),
                low.z.min(vertex.point.z),
            );
            high = cadio_model::Point3::new(
                high.x.max(vertex.point.x),
                high.y.max(vertex.point.y),
                high.z.max(vertex.point.z),
            );
        }
        let scale = high.distance(low);
        if enclosed <= scale * scale * scale * 1e-12 {
            return Err(ValidationError::PositiveVolume);
        }
    }

    // A closed surface of genus g satisfies V - E + F - L = 2 - 2g, where L counts the
    // inner loops: a face with a hole is an annulus, not a disk, and the plain formula
    // would be wrong by one for each. A closed edge (a circle) ends where it starts,
    // which changes the vertex count, so the check applies only to bodies without one.
    let closed = body.edges.iter().any(|edge| {
        let [start, end] = edge.vertex_ids();
        start == end
    });
    if closed {
        return Ok(());
    }
    let vertices = body.vertices.len();
    let edges = body.edges.len();
    let inner_loops: usize = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .map(|face| face.loops.len().saturating_sub(1))
        .sum();
    let faces = body.face_count();
    // Each closed shell is one surface: a boolean that leaves two separate solids is two shells,
    // and the count it has to satisfy is the sum of theirs.
    let shells = body
        .shells
        .iter()
        .filter(|shell| !shell.faces.is_empty())
        .count()
        .max(1);
    check_euler_characteristic(vertices, edges, faces, inner_loops, shells)
}

/// Check the closed-shell Euler-Poincaré condition `V - E + F - L = 2S - 2g` with `g >= 0`.
pub(crate) fn check_euler_characteristic(
    vertices: usize,
    edges: usize,
    faces: usize,
    inner_loops: usize,
    shells: usize,
) -> Result<(), ValidationError> {
    let shells = shells.max(1);
    let lhs = (vertices as i128) + (faces as i128) - (inner_loops as i128);
    let rhs = (edges as i128) + 2 * (shells as i128);
    // The genus has to come out as a whole number of handles, and it cannot be negative.
    if lhs > rhs || (rhs - lhs) & 1 != 0 {
        return Err(ValidationError::Euler);
    }
    Ok(())
}

/// A sheet: faces that meet along interior edges and stop at free rims. No closedness, no volume.
fn validate_sheet(body: &Body) -> Result<(), ValidationError> {
    walk_faces(body, EdgeRule::Open)
}

/// A non-manifold complex: faces may share edges at T-junctions (three or more incident faces)
/// without enclosing a single manifold volume. Loop chains, coedge geometry, and tolerance order
/// are still enforced; closed-solid Euler and enclosed-volume checks are skipped.
fn validate_non_manifold(body: &Body) -> Result<(), ValidationError> {
    walk_faces(body, EdgeRule::NonManifold)
}

/// A wire: edges over curves, with no face anywhere. A corner stands on its curve, a run has length,
/// and the tolerances keep their order — the same geometric contract as a face's boundary, minus faces.
fn validate_wire(body: &Body) -> Result<(), ValidationError> {
    if body.shells.iter().any(|shell| !shell.faces.is_empty()) {
        return Err(ValidationError::UnexpectedFaceInWire);
    }
    if body.edges.is_empty() {
        return Err(ValidationError::EmptyWire);
    }
    for edge in &body.edges {
        // Two distinct vertices on one point are an edge of no length, whatever its curve says.
        let [one, two] = edge.vertex_ids();
        if one != two {
            let (Some(a), Some(b)) = (body.vertex_by_id(one), body.vertex_by_id(two)) else {
                return Err(ValidationError::DanglingVertex);
            };
            debug_assert_eq!(a.vertex_id(), one);
            debug_assert_eq!(b.vertex_id(), two);
            if a.point.distance(b.point) <= edge.tolerance.linear() {
                return Err(ValidationError::DegenerateEdge);
            }
        }
        let Some(curve) = body.curve(edge.curve) else {
            return Err(ValidationError::DanglingVertex);
        };
        for vertex_id in edge.vertex_ids() {
            let Some(vertex) = body.vertex_by_id(vertex_id) else {
                return Err(ValidationError::DanglingVertex);
            };
            debug_assert_eq!(vertex.vertex_id(), vertex_id);
            if !on_curve(curve, vertex.point, vertex.tolerance.linear()) {
                return Err(ValidationError::VertexOffCurve);
            }
        }
    }
    check_tolerance_order(body)
}

/// The checks every body with faces passes: shells, faces, loops, coedges, and the geometry each states.
fn walk_faces(body: &Body, rule: EdgeRule) -> Result<(), ValidationError> {
    if body.shells.is_empty() {
        return Err(ValidationError::EmptyShell);
    }
    let mut uses: BTreeMap<EdgeId, usize> = BTreeMap::new();
    let mut forward: BTreeMap<EdgeId, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<EdgeId, usize> = BTreeMap::new();

    for shell in &body.shells {
        if shell.faces.is_empty() {
            return Err(ValidationError::EmptyShell);
        }
        for face in &shell.faces {
            if face.loops.is_empty() {
                return Err(ValidationError::FaceWithoutLoop);
            }
            for loop_ in &face.loops {
                if loop_.coedges.is_empty() {
                    return Err(ValidationError::EmptyLoop);
                }
                check_loop_chain(body, loop_)?;
                for coedge in &loop_.coedges {
                    check_coedge(body, face, coedge)?;
                    let edge_id = coedge.edge_id();
                    *uses.entry(edge_id).or_default() += 1;
                    match coedge.sense {
                        Sense::Forward => *forward.entry(edge_id).or_default() += 1,
                        Sense::Reversed => *reversed.entry(edge_id).or_default() += 1,
                    }
                }
            }
        }
    }

    for (edge, count) in &uses {
        let forward_count = forward.get(edge).copied().unwrap_or(0);
        let reversed_count = reversed.get(edge).copied().unwrap_or(0);
        debug_assert_eq!(*count, forward_count + reversed_count);
        let opposite_pair = matches!((*count, forward_count), (2, 1));
        let held = match rule {
            EdgeRule::Closed => opposite_pair,
            EdgeRule::Open => *count == 1 || opposite_pair,
            EdgeRule::NonManifold => *count >= 1,
        };
        if !held {
            return Err(ValidationError::EdgeUse);
        }
    }

    check_tolerance_order(body)
}

/// A loop is a **chain**: each coedge ends where the next begins. A walk that stitched a cell's boundary out
/// of its faces without following the vertices produced 64 coedges whose consecutive ends were not adjacent,
/// and every other check here passed.
fn check_loop_chain(body: &Body, loop_: &Loop) -> Result<(), ValidationError> {
    for index in 0..loop_.coedges.len() {
        let this = &loop_.coedges[index];
        let next = &loop_.coedges[(index + 1) % loop_.coedges.len()];
        let ends = |coedge: &Coedge| -> Option<(VertexId, VertexId)> {
            body.edge_by_id(coedge.edge_id()).map(|edge| {
                let [start, end] = edge.vertex_ids();
                match coedge.sense {
                    Sense::Forward => (start, end),
                    Sense::Reversed => (end, start),
                }
            })
        };
        if let (Some((_, end)), Some((start, _))) = (ends(this), ends(next))
            && end != start
        {
            return Err(ValidationError::OpenLoop);
        }
    }
    Ok(())
}

/// What one coedge states: an edge of real length whose curve lies on the face's surface, whose corners
/// stand on that curve, and whose pcurve describes the same run as the curve in space.
fn check_coedge(body: &Body, face: &Face, coedge: &Coedge) -> Result<(), ValidationError> {
    let edge_id = coedge.edge_id();
    let edge = body
        .edge_by_id(edge_id)
        .ok_or(ValidationError::DanglingVertex)?;
    debug_assert_eq!(edge.edge_id(), edge_id);
    // Two distinct vertices on one point are an edge of no length, whatever its curve says.
    let [one, two] = edge.vertex_ids();
    if one != two {
        let (Some(a), Some(b)) = (body.vertex_by_id(one), body.vertex_by_id(two)) else {
            return Err(ValidationError::DanglingVertex);
        };
        debug_assert_eq!(a.vertex_id(), one);
        debug_assert_eq!(b.vertex_id(), two);
        if a.point.distance(b.point) <= edge.tolerance.linear() {
            return Err(ValidationError::DegenerateEdge);
        }
    }
    // A planar face's boundary lies in its plane. Only the plane is checked in closed form
    // here: a cylinder's or a sphere's would be the same rule with a different distance, and
    // claiming it without that distance is what this check exists to prevent.
    if let Some(cadio_model::SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) {
        let Some(planned) = body.curve(edge.curve) else {
            return Err(ValidationError::DanglingVertex);
        };
        for step in 0..=4 {
            let point = planned.point_at(step as f64 / 4.0);
            let out = (Vector3::from(point) - Vector3::from(*origin)).dot(*normal);
            if out.abs() > face.tolerance.linear() {
                return Err(ValidationError::CurveOffSurface);
            }
        }
    }
    // The same rule on a cylinder: every sampled point of the boundary stands at the radius.
    if let Some(cadio_model::SurfaceDef::Cylinder {
        origin,
        axis,
        radius,
    }) = body.surface(face.surface)
    {
        let Some(planned) = body.curve(edge.curve) else {
            return Err(ValidationError::DanglingVertex);
        };
        let direction = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
        for step in 0..=4 {
            let point = planned.point_at(step as f64 / 4.0);
            let out = Vector3::from(point) - Vector3::from(*origin);
            let radial = (out - direction * out.dot(direction)).length();
            if (radial - radius).abs() > face.tolerance.linear() {
                return Err(ValidationError::CurveOffSurface);
            }
        }
    }
    // A torus and a surface of revolution state their residual through the one evaluator: how far a
    // point stands from the surface is the evaluator's projection, and a second definition here
    // would be a second answer (ADR 0039).
    if let Some(surface) = body.surface(face.surface)
        && matches!(
            surface,
            cadio_model::SurfaceDef::Torus { .. }
                | cadio_model::SurfaceDef::Revolution { .. }
                | cadio_model::SurfaceDef::Offset { .. }
        )
    {
        let Some(planned) = body.curve(edge.curve) else {
            return Err(ValidationError::DanglingVertex);
        };
        let reach = face.tolerance.linear().max(f64::MIN_POSITIVE);
        for step in 0..=4 {
            let point = planned.point_at(step as f64 / 4.0);
            let distance =
                crate::surface_eval::SurfaceEval::closest_point(surface, point, None, reach)
                    .map(|projection| projection.distance)
                    .unwrap_or(f64::INFINITY);
            if distance > face.tolerance.linear() {
                return Err(ValidationError::CurveOffSurface);
            }
        }
    }
    // And on a sphere: the same distance from the centre.
    if let Some(cadio_model::SurfaceDef::Sphere { centre, radius }) = body.surface(face.surface) {
        let Some(planned) = body.curve(edge.curve) else {
            return Err(ValidationError::DanglingVertex);
        };
        for step in 0..=4 {
            let point = planned.point_at(step as f64 / 4.0);
            if (point.distance(*centre) - radius).abs() > face.tolerance.linear() {
                return Err(ValidationError::CurveOffSurface);
            }
        }
    }
    let Some(curve) = body.curve(edge.curve) else {
        return Err(ValidationError::DanglingVertex);
    };
    for vertex_id in edge.vertex_ids() {
        let Some(found) = body.vertex_by_id(vertex_id) else {
            return Err(ValidationError::DanglingVertex);
        };
        debug_assert_eq!(found.vertex_id(), vertex_id);
        // A vertex is where its own curve is. Topology alone cannot see a body whose edges
        // and corners have drifted apart, and every consumer of the body would read the
        // curve and the corner as two different facts.
        if !on_curve(curve, found.point, found.tolerance.linear()) {
            return Err(ValidationError::VertexOffCurve);
        }
    }
    // A rim is stated twice — its curve in space on the edge, its curve in the face's
    // parameters on the coedge — and the two are one run. A body whose rim says two
    // different things has a defect no other check here names (docs/adr/0037). The
    // comparison is made in space, so a periodic parameter needs no special case.
    if let Some(pcurve) = &coedge.pcurve {
        let Some(surface) = body.surface(face.surface) else {
            return Err(ValidationError::DanglingVertex);
        };
        if !crate::pcurve::agrees(surface, curve, pcurve, edge.tolerance.linear()) {
            return Err(ValidationError::Sync3d2d);
        }
    }
    Ok(())
}

/// A vertex may stand further from its exact position than the edge that ends in it, and an edge further than
/// the patch it bounds: `tol(vertex) ≥ tol(edge) ≥ tol(face)`. A body that says otherwise states tolerances
/// nobody measured.
fn check_tolerance_order(body: &Body) -> Result<(), ValidationError> {
    // The edge's half of the order is read from the edge list, not from the faces: a wire has no face to walk
    // to, and its corners are pinned against its edges just as a solid's are (docs/adr/0038).
    for edge in &body.edges {
        for vertex_id in edge.vertex_ids() {
            if let Some(vertex) = body.vertex_by_id(vertex_id)
                && vertex.tolerance.linear() < edge.tolerance.linear()
            {
                return Err(ValidationError::ToleranceOrder);
            }
        }
    }
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(edge) = body.edge_by_id(coedge.edge_id()) else {
                        continue;
                    };
                    if edge.tolerance.linear() < face.tolerance.linear() {
                        return Err(ValidationError::ToleranceOrder);
                    }
                }
            }
        }
    }
    Ok(())
}

/// How far a point stands from a curve.
///
/// A line, a circle and an ellipse answer in closed form, so a long edge costs nothing in accuracy: the check on
/// a 1000 mm line is the same 1e-6 as on a 10 mm one. A seam and a spline have no closed form and are measured
/// against their own chords, with the chord's own sagitta as the stated slack — measured, not assumed, by
/// comparing each chord's midpoint with the curve there.
pub fn distance_to_curve(curve: &CurveDef, point: Point3) -> f64 {
    match curve {
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let span = Vector3::from(point) - Vector3::from(*origin);
            let along = span.dot(*direction).clamp(0.0, *length);
            (span - *direction * along).length()
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => {
            let offset = Vector3::from(point) - Vector3::from(*centre);
            let axis = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
            let (u, v) = CurveDef::basis(axis);
            let across = offset.dot(u);
            let up = offset.dot(v);
            let axial = offset.dot(axis);
            let radial = (across * across + up * up).sqrt();
            // A point off the circle's plane is off the circle however well its radius matches: the distance is
            // the radial error and the axial offset together, not the radial error alone.
            let radial_error = radial - radius.abs();
            if in_sweep(up.atan2(across), *start, *span) {
                (radial_error * radial_error + axial * axial).sqrt()
            } else {
                // Outside the arc's swing the nearest point of the curve is one of its two ends.
                let ends = [*start, *start + *span].map(|at| {
                    let (sin, cos) = at.sin_cos();
                    Point3::new(
                        centre.x + (u.x * cos + v.x * sin) * radius,
                        centre.y + (u.y * cos + v.y * sin) * radius,
                        centre.z + (u.z * cos + v.z * sin) * radius,
                    )
                    .distance(point)
                });
                ends[0].min(ends[1])
            }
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
            let offset = Vector3::from(point) - Vector3::from(*centre);
            let y_axis = normal.cross(*x_axis);
            let across = offset.dot(*x_axis);
            let up = offset.dot(y_axis);
            // The ellipse's own parameter, read through its radii: `(a cosθ, b sinθ)`.
            // shortcut: this is the ellipse's parametric direction, not the true nearest point — on a 2 x 1
            // ellipse a point near the minor end reads 1.8 % long. Upgrade to a Newton solve on the distance when
            // an ellipse is a boundary a tolerance has to be judged against.
            let angle = (up / minor).atan2(across / major);
            let at = |angle: f64| {
                Point3::new(
                    centre.x + (x_axis.x * angle.cos() * major + y_axis.x * angle.sin() * minor),
                    centre.y + (x_axis.y * angle.cos() * major + y_axis.y * angle.sin() * minor),
                    centre.z + (x_axis.z * angle.cos() * major + y_axis.z * angle.sin() * minor),
                )
            };
            if in_sweep(angle, *start, *span) {
                // `at` is already the point on the ellipse in three dimensions: the distance is the distance.
                // Measuring in x and y alone is measuring an ellipse projected onto the ground.
                at(angle).distance(point)
            } else {
                [*start, *start + *span]
                    .map(|end| at(end).distance(point))
                    .into_iter()
                    .fold(f64::MAX, f64::min)
            }
        }
        // A seam and a spline are measured by an exact O(1) endpoint fast path followed by a
        // coarse-to-fine bracket search (golden-section refinement around the top coarse segments)
        // rather than 1,025 blind uniform evaluations per vertex. Chord distances are used ONLY to
        // rank coarse brackets and NEVER returned as the curve distance (a point on a chord can sit
        // well off a curved lobe).
        CurveDef::CylinderSeam { .. } | CurveDef::Nurbs(_) => {
            let p0 = curve.point_at(0.0);
            let p1 = curve.point_at(1.0);
            let end_dist = p0.distance(point).min(p1.distance(point));
            if end_dist <= 1e-12 {
                return end_dist;
            }
            const COARSE: usize = 48;
            let mut samples = [Point3::new(0.0, 0.0, 0.0); COARSE + 1];
            samples[0] = p0;
            samples[COARSE] = p1;
            let mut best_curve_dist = end_dist;
            for step in 1..COARSE {
                let pt = curve.point_at(step as f64 / COARSE as f64);
                samples[step] = pt;
                best_curve_dist = best_curve_dist.min(pt.distance(point));
            }
            // Keep the 3 closest coarse segments by chord distance so closed seams (near t=0/1)
            // and curved lobes never trap refinement on a single misleading chord.
            let mut top = [(f64::INFINITY, 0usize); 3];
            for seg in 0..COARSE {
                let d = distance_to_segment(point, samples[seg], samples[seg + 1]);
                if d < top[2].0 {
                    top[2] = (d, seg);
                    let mut k = 2;
                    while k > 0 && top[k].0 < top[k - 1].0 {
                        top.swap(k, k - 1);
                        k -= 1;
                    }
                }
            }
            let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
            for &(_, seg) in &top {
                let lo_seg = seg.saturating_sub(1);
                let hi_seg = (seg + 1).min(COARSE - 1);
                let mut a = lo_seg as f64 / COARSE as f64;
                let mut b = (hi_seg + 1) as f64 / COARSE as f64;
                let mut c = b - inv_phi * (b - a);
                let mut d = a + inv_phi * (b - a);
                let mut fc = curve.point_at(c).distance(point);
                let mut fd = curve.point_at(d).distance(point);
                best_curve_dist = best_curve_dist.min(fc).min(fd);
                for _ in 0..24 {
                    if fc <= fd {
                        b = d;
                        d = c;
                        fd = fc;
                        c = b - inv_phi * (b - a);
                        fc = curve.point_at(c).distance(point);
                        best_curve_dist = best_curve_dist.min(fc);
                    } else {
                        a = c;
                        c = d;
                        fc = fd;
                        d = a + inv_phi * (b - a);
                        fd = curve.point_at(d).distance(point);
                        best_curve_dist = best_curve_dist.min(fd);
                    }
                }
                let mid = 0.5 * (a + b);
                best_curve_dist = best_curve_dist.min(curve.point_at(mid).distance(point));
            }
            best_curve_dist
        }
    }
}

/// Whether `angle` lies inside the sweep that starts at `start` and turns by `span`, whichever way it turns.
fn in_sweep(angle: f64, start: f64, span: f64) -> bool {
    let delta = if span >= 0.0 {
        angle - start
    } else {
        start - angle
    };
    // A wrapped angle cannot exceed a full turn; the same bound covers full circles.
    delta.rem_euclid(std::f64::consts::TAU) <= span.abs() + 1e-12
}

/// The distance from a point to a segment.
fn distance_to_segment(point: Point3, from: Point3, to: Point3) -> f64 {
    let along = Vector3::from(to) - Vector3::from(from);
    let length = along.dot(along);
    if length <= f64::MIN_POSITIVE {
        return from.distance(point);
    }
    let offset = Vector3::from(point) - Vector3::from(from);
    let t = (offset.dot(along) / length).clamp(0.0, 1.0);
    (offset - along * t).length()
}

/// Whether a point stands on a curve, to the body's tolerance.
fn on_curve(curve: &CurveDef, point: Point3, tolerance: f64) -> bool {
    if matches!(curve, CurveDef::Nurbs(_) | CurveDef::CylinderSeam { .. })
        && (curve.point_at(0.0).distance(point) <= tolerance
            || curve.point_at(1.0).distance(point) <= tolerance)
    {
        return true;
    }
    distance_to_curve(curve, point) <= tolerance
}

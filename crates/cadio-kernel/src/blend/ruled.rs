use super::*;

// ---------------------------------------------------------------------------------------------
// The pieces a rebuilt boundary is made of.
// ---------------------------------------------------------------------------------------------

/// One new edge, named by the geometry that mints it, so two faces that share it share its id.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Piece {
    /// The line a face's boundary moves to, along one side of one selected edge.
    Trim { plan: u64, side: u8 },
    /// The curve a blend stops on, shared by every blend that ends at that vertex.
    Cross { vertex: u64 },
    /// The leg from a mid-face cap vertex `vertex` to the trim anchor on `side` (`0` or `1`).
    CapLeg { vertex: u64, side: u8 },
    /// The arc a three-edge fillet corner is bounded by, one per blend strip.
    CornerArc { plan: u64, vertex: u64 },
    /// The curve on a strip's cylinder bounding a mixed convex/concave 3-edge corner.
    MixedCornerCurve { plan: u64, vertex: u64 },
    /// One half of the split curve on a mixed convex/concave 3-edge corner (forming a 4-sided Coons patch).
    MixedCornerHalf { plan: u64, vertex: u64, half: u8 },
    /// The ray from a face's corner to the point three chamfer planes meet at.
    Ray { vertex: u64, face: u64 },
}

#[derive(Clone)]
pub(super) struct PieceUse {
    pub(super) edge: EntityId,
    pub(super) ends: [EntityId; 2],
    /// The sense the faces that already carry this piece leave the next one.
    pub(super) used: Option<Sense>,
}

/// The body being built: identities, entities, and the pieces already minted.
pub(super) struct Sink {
    pub(super) builder: Builder,
    pub(super) tolerance: Tolerance,
    pub(super) vertices: Vec<Vertex>,
    pub(super) edges: Vec<Edge>,
    pub(super) curves: Vec<CurveDef>,
    pub(super) surfaces: Vec<SurfaceDef>,
}

impl Sink {
    pub(super) fn vertex_at(&mut self, point: Point3) -> EntityId {
        self.vertex_at_tol(point, self.tolerance)
    }

    pub(super) fn vertex_at_tol(&mut self, point: Point3, hint_tol: Tolerance) -> EntityId {
        let base_reach = self.tolerance.linear().max(hint_tol.linear()).max(1e-12);
        if let Some(found) = self
            .vertices
            .iter()
            .filter(|vertex| {
                let reach = base_reach.max(vertex.tolerance.linear());
                vertex.point.distance(point) <= reach
            })
            .min_by(|a, b| a.point.distance(point).total_cmp(&b.point.distance(point)))
        {
            return found.id;
        }
        let id = self.builder.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance.union(hint_tol),
        });
        id
    }

    pub(super) fn point_of(&self, id: EntityId) -> Option<Point3> {
        self.vertices
            .iter()
            .find(|vertex| vertex.id == id)
            .map(|vertex| vertex.point)
    }

    pub(super) fn push_edge(&mut self, curve: CurveDef, ends: [EntityId; 2]) -> EntityId {
        self.push_edge_tol(curve, ends, self.tolerance)
    }

    pub(super) fn push_edge_tol(
        &mut self,
        curve: CurveDef,
        ends: [EntityId; 2],
        edge_tol: Tolerance,
    ) -> EntityId {
        let tol = self.tolerance.union(edge_tol);
        let reference = CurveRef(self.curves.len());
        self.curves.push(curve);
        for vid in ends {
            if let Some(v) = self.vertices.iter_mut().find(|v| v.id == vid) {
                v.tolerance = v.tolerance.union(tol);
            }
        }
        let id = self.builder.id();
        self.edges.push(Edge {
            id,
            curve: reference,
            vertices: ends,
            tolerance: tol,
        });
        id
    }

    pub(super) fn push_surface(&mut self, surface: SurfaceDef) -> SurfaceRef {
        let reference = SurfaceRef(self.surfaces.len());
        self.surfaces.push(surface);
        reference
    }
}

// ---------------------------------------------------------------------------------------------
// The rebuild.
// ---------------------------------------------------------------------------------------------

pub(super) struct Cutter<'a> {
    pub(super) body: &'a Body,
    pub(super) index: BodyIndex,
    pub(super) plans: &'a [Plan],
    pub(super) model: &'a Model,
    pub(super) plan_of_edge: BTreeMap<u64, usize>,
    pub(super) shape: Shape,
    pub(super) sink: Sink,
    pub(super) pieces: BTreeMap<Piece, PieceUse>,
}

impl Cutter<'_> {
    /// When two straight trims meet, their supporting face has no area
    /// left. Its two neighbours must use the same edge in opposite senses.
    fn join_touching_trims(&mut self, loops: &[Loop]) -> bool {
        let [boundary] = loops else { return false };
        let [first, second] = boundary.coedges.as_slice() else {
            return false;
        };
        // At least one boundary belongs to this operation. The other may
        // already bound a neighbouring strip made by an earlier operation.
        for (new, keep) in [(second, first), (first, second)] {
            let Some((_, trim)) = self
                .pieces
                .iter_mut()
                .find(|(key, piece)| matches!(key, Piece::Trim { .. }) && piece.edge == new.edge)
            else {
                continue;
            };
            let Some(edge) = self.sink.edges.iter().find(|e| e.id == keep.edge) else {
                return false;
            };
            let [a, b] = edge.vertices;
            if new.edge == keep.edge
                || !matches!(
                    self.sink.curves.get(edge.curve.0),
                    Some(CurveDef::Line { .. })
                )
                || (trim.ends != [a, b] && trim.ends != [b, a])
            {
                return false;
            }
            *trim = PieceUse {
                edge: edge.id,
                ends: edge.vertices,
                used: Some(keep.sense.flipped()),
            };
            return true;
        }
        false
    }
}

pub(super) fn ruled(
    body: &Body,
    index: &BodyIndex,
    plans: &[Plan],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<BlendResult, KernelError> {
    let model = model(body, index, plans, shape, tolerance)?;
    clearance::require_retained_cavities(body, plans, tolerance.linear())?;
    let sink = Sink {
        builder: Builder::starting_at(first_free_id(body)).journalled(),
        tolerance,
        // The corners a blend retires leave with the edges they ended; every other entity stays,
        // under its own identity, until a trim moves it.
        vertices: body
            .vertices
            .iter()
            .filter(|vertex| !model.retired.contains(&vertex.id.value()))
            .cloned()
            .collect(),
        edges: body
            .edges
            .iter()
            .filter(|edge| !plans.iter().any(|plan| plan.edge == edge.id))
            .cloned()
            .collect(),
        curves: body.curves.clone(),
        surfaces: body.surfaces.clone(),
    };
    let mut plan_of_edge: BTreeMap<u64, usize> = BTreeMap::new();
    for (position, plan) in plans.iter().enumerate() {
        plan_of_edge.insert(plan.edge.value(), position);
    }
    let mut cutter = Cutter {
        body,
        index: index.clone(),
        plans,
        model: &model,
        plan_of_edge,
        shape,
        sink,
        pieces: BTreeMap::new(),
    };
    // A blend does not merge shells: a body that arrives as two closed shells leaves as two, and
    // each new face joins the shell it was cut from.
    let mut occupants: Vec<Vec<Face>> = vec![Vec::new(); body.shells.len()];
    let mut gone = Vec::new();
    let mut shell_of: BTreeMap<u64, usize> = BTreeMap::new();
    for (index, shell) in body.shells.iter().enumerate() {
        for face in &shell.faces {
            shell_of.insert(face.id.value(), index);
        }
    }
    for (index, shell) in body.shells.iter().enumerate() {
        let occupants = &mut occupants[index];
        for face in &shell.faces {
            if !model.affected.contains(&face.id.value()) {
                occupants.push(face.clone());
                continue;
            }
            let frame = *model.frames.get(&face.id.value()).ok_or_else(|| {
                refuse("a face a blend would trim is not a plane, which is outside this closure")
            })?;
            let mut loops = Vec::with_capacity(face.loops.len());
            for limit in &face.loops {
                loops.push(cutter.rebuilt(frame, face.id, limit)?);
            }
            if cutter.join_touching_trims(&loops) {
                gone.push(face.id);
                continue;
            }
            let domain = loop_domain(frame, &loops, &cutter.sink);
            occupants.push(Face {
                id: face.id,
                surface: face.surface,
                sense: face.sense,
                loops,
                domain,
                tolerance: face.tolerance,
            });
        }
    }
    if !model.tangent_caps.is_empty() {
        split_tangent_seam_faces(body, &mut occupants, &mut cutter, &model, tolerance)?;
    }
    for (position, plan) in plans.iter().enumerate() {
        let strip = cutter.strip(position, plan)?;
        let index = shell_of
            .get(&plan.sides[0].face.value())
            .copied()
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.push(strip);
        }
    }
    let corners: Vec<(EntityId, Corner)> = model
        .corners
        .iter()
        .map(|(vertex, corner)| (*vertex, corner.clone()))
        .collect();
    for (vertex, corner) in &corners {
        let new_patches = cutter.patches(*vertex, corner)?;
        if new_patches.is_empty() {
            continue;
        }
        let index = plans
            .iter()
            .find(|plan| plan.ends.contains(vertex))
            .and_then(|plan| shell_of.get(&plan.sides[0].face.value()).copied())
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.extend(new_patches);
        }
    }
    // Emit planar setback end-cap faces for any `Knot::MidFaceCap` / `Knot::TangentCap` vertices.
    let mid_caps: Vec<EntityId> = model
        .knots
        .iter()
        .filter_map(|(&v, &k)| matches!(k, Knot::MidFaceCap | Knot::TangentCap).then_some(v))
        .collect();
    for vertex in mid_caps {
        let cap = cutter.mid_face_cap(vertex)?;
        let index = plans
            .iter()
            .find(|plan| plan.ends.contains(&vertex))
            .and_then(|plan| shell_of.get(&plan.sides[0].face.value()).copied())
            .unwrap_or(0);
        if let Some(shell) = occupants.get_mut(index) {
            shell.push(cap);
        }
    }
    // An edge no rebuilt face states any more has left the body — a seam the trims retired, or a
    // side edge the setback collapsed — and the journal says so rather than leaving a record that
    // points at a corner which is no longer there.
    let live: BTreeSet<u64> = occupants
        .iter()
        .flatten()
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge.value())
        .collect();
    cutter.sink.edges.retain(|edge| {
        if live.contains(&edge.id.value()) {
            true
        } else {
            gone.push(edge.id);
            false
        }
    });
    let mut journal = cutter.sink.builder.take_journal().unwrap_or_default();
    for plan in plans {
        journal.deleted(plan.edge);
    }
    for id in gone {
        journal.deleted(id);
    }
    for (&vertex, &knot) in &model.knots {
        if !matches!(knot, Knot::MidFaceCap | Knot::TangentCap) {
            journal.deleted(vertex);
        }
    }
    let body_id = cutter.sink.builder.id();
    let mut out = Body {
        id: body_id,
        kind: BodyKind::Solid,
        // A blend rebuilds the boundary, so the body it produces was not swept: saying it was
        // would be a fact about a profile that no longer describes it.
        sweep: None,
        shells: shells_after_clearance(body, occupants)?,
        edges: cutter.sink.edges,
        vertices: cutter.sink.vertices,
        surfaces: cutter.sink.surfaces,
        curves: cutter.sink.curves,
        tolerance,
    };
    wind_outward(&mut out);
    crate::pcurve::fill_pcurves(&mut out);
    grade_blend_tolerance_order(&mut out, &journal);
    crate::validate::validate(&out).map_err(|error| KernelError::InvalidTopology {
        check: error.check(),
    })?;
    crate::classify::validate_openings(&out, |id| model.affected.contains(&id.value()))?;
    validate_rebuilt_planar_loops(&out, &model, tolerance.linear())?;
    Ok(BlendResult { body: out, journal })
}

/// Ensure rebuilt planar faces with multiple loops keep every internal loop strictly inside the
/// outer boundary and mutually disjoint (preventing colliding opposing island-rib blends).
fn validate_rebuilt_planar_loops(body: &Body, model: &Model, tol: f64) -> Result<(), KernelError> {
    let slack = (tol * 16.0).max(0.0);
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        if !model.affected.contains(&face.id.value()) || face.loops.len() < 2 {
            continue;
        }
        let Some(frame) = frame_of(body, face.id) else {
            continue;
        };
        let mut outer_rings: Vec<(Vec<Point2>, [f64; 4])> = Vec::new();
        let mut inner_rings: Vec<(Vec<Point2>, [f64; 4])> = Vec::new();
        for loop_ in &face.loops {
            let ring: Vec<Point2> = crate::tessellate::ring_of_loop(body, loop_, body.tolerance)
                .into_iter()
                .map(|p| frame.to_2d(p))
                .collect();
            if ring.len() < 3 {
                continue;
            }
            let aabb = ring_aabb(&ring);
            if loop_.internal {
                inner_rings.push((ring, aabb));
            } else {
                outer_rings.push((ring, aabb));
            }
        }
        validate_planar_loop_rings(&outer_rings, &mut inner_rings, slack)?;
    }
    Ok(())
}

fn validate_planar_loop_rings(
    outer_rings: &[(Vec<Point2>, [f64; 4])],
    inner_rings: &mut [(Vec<Point2>, [f64; 4])],
    slack: f64,
) -> Result<(), KernelError> {
    // Sweep-and-prune by min_x turns O(N^2) pairwise hole checks (e.g. 544-hole PCBs) into
    // O(N log N + K) while preserving exact collision/containment semantics.
    inner_rings.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
    for i in 0..inner_rings.len() {
        let box_i = inner_rings[i].1;
        // Each internal loop must remain strictly inside the outer boundary.
        if let Some((outer, outer_box)) = outer_rings.first()
            && (!aabbs_within(box_i, *outer_box, slack)
                || rings_intersect_or_touch(&inner_rings[i].0, outer, slack)
                || !ring_contains_point(outer, inner_rings[i].0[0]))
        {
            return Err(refuse(
                "rebuilt internal loop intersects or escapes the face outer boundary",
            ));
        }
        // Distinct internal loops on the same planar face must remain disjoint.
        for j in (i + 1)..inner_rings.len() {
            let box_j = inner_rings[j].1;
            if box_j[0].is_finite() && box_i[2].is_finite() && box_j[0] > box_i[2] + slack {
                break;
            }
            if !aabbs_within(box_i, box_j, slack) {
                continue;
            }
            if rings_intersect_or_touch(&inner_rings[i].0, &inner_rings[j].0, slack)
                || ring_contains_point(&inner_rings[i].0, inner_rings[j].0[0])
                || ring_contains_point(&inner_rings[j].0, inner_rings[i].0[0])
            {
                return Err(refuse(
                    "opposing island blend trim loops collide on the shared support face",
                ));
            }
        }
    }
    Ok(())
}

fn ring_aabb(ring: &[Point2]) -> [f64; 4] {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for p in ring {
        min_x = min_x.min(p.x);
        min_y = min_y.min(p.y);
        max_x = max_x.max(p.x);
        max_y = max_y.max(p.y);
    }
    [min_x, min_y, max_x, max_y]
}

fn aabbs_within(a: [f64; 4], b: [f64; 4], slack: f64) -> bool {
    !(a[2] + slack < b[0] || b[2] + slack < a[0] || a[3] + slack < b[1] || b[3] + slack < a[1])
}

fn rings_intersect_or_touch(a: &[Point2], b: &[Point2], slack: f64) -> bool {
    if a.len() < 2 || b.len() < 2 {
        return false;
    }
    let a_box = ring_aabb(a);
    let b_box = ring_aabb(b);
    if !aabbs_within(a_box, b_box, slack) {
        return false;
    }
    let b_segs: Vec<(Point2, Point2, [f64; 4])> = (0..b.len())
        .filter_map(|j| {
            let (q0, q1) = (b[j], b[(j + 1) % b.len()]);
            let q_box = [
                q0.x.min(q1.x),
                q0.y.min(q1.y),
                q0.x.max(q1.x),
                q0.y.max(q1.y),
            ];
            aabbs_within(q_box, a_box, slack).then_some((q0, q1, q_box))
        })
        .collect();
    if b_segs.is_empty() {
        return false;
    }
    let seg_dist = |p0: Point2, p1: Point2, q0: Point2, q1: Point2| -> f64 {
        let cross =
            |o: Point2, u: Point2, v: Point2| (u.x - o.x) * (v.y - o.y) - (u.y - o.y) * (v.x - o.x);
        let c1 = cross(p0, p1, q0);
        let c2 = cross(p0, p1, q1);
        let c3 = cross(q0, q1, p0);
        let c4 = cross(q0, q1, p1);
        if ((c1 > 0.0 && c2 < 0.0) || (c1 < 0.0 && c2 > 0.0))
            && ((c3 > 0.0 && c4 < 0.0) || (c3 < 0.0 && c4 > 0.0))
        {
            return 0.0;
        }
        let pt_seg = |p: Point2, s0: Point2, s1: Point2| -> f64 {
            let dx = s1.x - s0.x;
            let dy = s1.y - s0.y;
            let len2 = dx * dx + dy * dy;
            let t = if len2 <= 0.0 {
                0.0
            } else {
                (((p.x - s0.x) * dx + (p.y - s0.y) * dy) / len2).clamp(0.0, 1.0)
            };
            Point2::new(s0.x + dx * t, s0.y + dy * t).distance(p)
        };
        pt_seg(p0, q0, q1)
            .min(pt_seg(p1, q0, q1))
            .min(pt_seg(q0, p0, p1))
            .min(pt_seg(q1, p0, p1))
    };
    for i in 0..a.len() {
        let (p0, p1) = (a[i], a[(i + 1) % a.len()]);
        let p_box = [
            p0.x.min(p1.x),
            p0.y.min(p1.y),
            p0.x.max(p1.x),
            p0.y.max(p1.y),
        ];
        if !aabbs_within(p_box, b_box, slack) {
            continue;
        }
        for &(q0, q1, q_box) in &b_segs {
            if !aabbs_within(p_box, q_box, slack) {
                continue;
            }
            if seg_dist(p0, p1, q0, q1) <= slack {
                return true;
            }
        }
    }
    false
}

fn ring_contains_point(ring: &[Point2], at: Point2) -> bool {
    let mut inside = false;
    for i in 0..ring.len() {
        let (one, other) = (ring[i], ring[(i + 1) % ring.len()]);
        if (one.y > at.y) != (other.y > at.y) {
            let crossing = one.x + (at.y - one.y) / (other.y - one.y) * (other.x - one.x);
            if crossing > at.x {
                inside = !inside;
            }
        }
    }
    inside
}

/// Make every loop run counter-clockwise seen from outside its face, the standard reading of a
/// boundary and the one `mass`'s spherical patch integral is written for.
///
/// The loops a body arrives with are not part of its contract — `validate` checks that a loop is a
/// chain, not which way round it runs, and the divergence integrals over a plane, a cylinder and a
/// torus do not read the winding at all. Over a **spherical** patch the winding is exactly the sign
/// of `∫ n dA`, and a patch wound the other way weighs its own ball's displacement with the wrong
/// sign. A blend rebuilds every loop it touches, so it states them all the standard way: one rule
/// for the whole body, decided from the faces that can answer.
pub(super) fn wind_outward(body: &mut Body) {
    if !runs_clockwise(body) {
        return;
    }
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            for loop_ in &mut face.loops {
                loop_.coedges.reverse();
                for coedge in &mut loop_.coedges {
                    coedge.sense = coedge.sense.flipped();
                }
            }
        }
    }
}

/// Whether this body's planar loops run the clock way seen from outside their own faces.
fn runs_clockwise(body: &Body) -> bool {
    for shell in &body.shells {
        for face in &shell.faces {
            let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
                continue;
            };
            let Some(normal) = normal.normalized() else {
                continue;
            };
            let outward = match face.sense {
                Sense::Forward => normal,
                Sense::Reversed => normal * -1.0,
            };
            let Some(frame) = Frame::of(*origin, outward) else {
                continue;
            };
            let Some(loop_) = face.outer_loop() else {
                continue;
            };
            let mut twice_area = 0.0;
            let mut previous: Option<Point2> = None;
            let mut first: Option<Point2> = None;
            for coedge in &loop_.coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                let (start, _) = directed(edge, coedge.sense);
                let Some(point) = body.vertex(start).map(|found| found.point) else {
                    continue;
                };
                let at = frame.to_2d(point);
                if let Some(was) = previous {
                    twice_area += was.x * at.y - at.x * was.y;
                } else {
                    first = Some(at);
                }
                previous = Some(at);
            }
            if let (Some(was), Some(at)) = (previous, first) {
                twice_area += was.x * at.y - at.x * was.y;
            }
            if twice_area.abs() > 1e-12 {
                return twice_area < 0.0;
            }
        }
    }
    false
}

/// The parameter box a rebuilt plane face covers, from its own boundary's samples.
pub(super) fn loop_domain(frame: Frame, loops: &[Loop], sink: &Sink) -> Option<Domain> {
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    let mut any = false;
    for loop_ in loops {
        for coedge in &loop_.coedges {
            let Some(edge) = sink.edges.iter().find(|edge| edge.id == coedge.edge) else {
                continue;
            };
            let Some(curve) = sink.curves.get(edge.curve.0) else {
                continue;
            };
            for step in 0..=8 {
                let at = step as f64 / 8.0;
                let at = match coedge.sense {
                    Sense::Forward => at,
                    Sense::Reversed => 1.0 - at,
                };
                let point = frame.to_2d(curve.point_at(at));
                for axis in 0..2 {
                    let value = if axis == 0 { point.x } else { point.y };
                    low[axis] = low[axis].min(value);
                    high[axis] = high[axis].max(value);
                }
                any = true;
            }
        }
    }
    if !any || !low[0].is_finite() || !high[0].is_finite() {
        return None;
    }
    Some(Domain::new(low[0], high[0], low[1], high[1]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn circle_ring(cx: f64, cy: f64, r: f64, segments: usize) -> (Vec<Point2>, [f64; 4]) {
        let ring: Vec<Point2> = (0..segments)
            .map(|k| {
                let angle = std::f64::consts::TAU * (k as f64) / (segments as f64);
                Point2::new(cx + r * angle.cos(), cy + r * angle.sin())
            })
            .collect();
        let aabb = ring_aabb(&ring);
        (ring, aabb)
    }

    fn rect_ring(x0: f64, y0: f64, x1: f64, y1: f64) -> (Vec<Point2>, [f64; 4]) {
        let ring = vec![
            Point2::new(x0, y0),
            Point2::new(x1, y0),
            Point2::new(x1, y1),
            Point2::new(x0, y1),
        ];
        let aabb = ring_aabb(&ring);
        (ring, aabb)
    }

    #[test]
    fn planar_loop_validation_handles_many_disjoint_holes_and_catches_collisions() {
        let outer = vec![rect_ring(-10.0, -10.0, 260.0, 160.0)];
        let slack = 1e-4;
        // 544 disjoint 64-segment circular holes on a 32x17 grid (matching high-hole-count PCBs).
        let mut disjoint_holes = Vec::with_capacity(544);
        for row in 0..17 {
            for col in 0..32 {
                let cx = 5.0 + col as f64 * 7.5;
                let cy = 5.0 + row as f64 * 8.5;
                disjoint_holes.push(circle_ring(cx, cy, 1.0, 64));
            }
        }
        validate_planar_loop_rings(&outer, &mut disjoint_holes, slack)
            .expect("544 disjoint holes strictly inside outer loop must validate cleanly");

        // Adding a colliding hole (touching within slack) must still be refused.
        let mut colliding = disjoint_holes.clone();
        colliding.push(circle_ring(6.99995, 5.0, 1.0, 64));
        assert!(
            validate_planar_loop_rings(&outer, &mut colliding, slack).is_err(),
            "holes within slack distance must be refused"
        );

        // Adding a nested hole completely inside another hole must still be refused.
        let mut nested = vec![
            circle_ring(20.0, 20.0, 3.0, 32),
            circle_ring(20.0, 20.0, 1.0, 32),
        ];
        assert!(
            validate_planar_loop_rings(&outer, &mut nested, slack).is_err(),
            "nested internal loops must be refused"
        );

        // A hole escaping or touching the outer loop must still be refused.
        let mut escaped = vec![circle_ring(270.0, 50.0, 1.0, 32)];
        assert!(
            validate_planar_loop_rings(&outer, &mut escaped, slack).is_err(),
            "internal loop outside outer boundary must be refused"
        );
        let mut crossing_outer = vec![circle_ring(259.5, 50.0, 1.0, 32)];
        assert!(
            validate_planar_loop_rings(&outer, &mut crossing_outer, slack).is_err(),
            "internal loop crossing outer boundary must be refused"
        );
    }
}

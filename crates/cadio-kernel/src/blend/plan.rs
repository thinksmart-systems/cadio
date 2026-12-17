use super::*;

// ---------------------------------------------------------------------------------------------
// The plan: one selected straight edge, its two planes, and where its blend meets them.
// ---------------------------------------------------------------------------------------------

/// One plane beside a selected edge.
#[derive(Clone, Copy)]
pub(super) struct Side {
    pub(super) face: EntityId,
    /// The material's normal: the surface's own, turned round when the face says so.
    pub(super) outward: Vector3,
    /// The unit direction in the face, square to the edge, pointing into the face.
    pub(super) inward: Vector3,
}

/// A selected straight edge and the geometry its blend needs.
#[derive(Clone)]
pub(super) struct Plan {
    pub(super) edge: EntityId,
    pub(super) ends: [EntityId; 2],
    pub(super) points: [Point3; 2],
    pub(super) direction: Vector3,
    pub(super) sides: [Side; 2],
    pub(super) convex: bool,
    /// How far each face is cut back from the edge (`sides[0]`, `sides[1]`).
    pub(super) setbacks: [f64; 2],
    /// A point on the blend's own centre line above `points[0]`: the ball's centre for a fillet.
    pub(super) centre: Option<Point3>,
}

impl Plan {
    pub(super) fn side_of(&self, face: EntityId) -> Option<usize> {
        if self.sides[0].face == face {
            Some(0)
        } else if self.sides[1].face == face {
            Some(1)
        } else {
            None
        }
    }

    /// The blend's centre above any point of its edge: the centre line is parallel to the edge.
    pub(super) fn centre_at(&self, end: Point3) -> Option<Point3> {
        self.centre.map(|centre| centre + (end - self.points[0]))
    }
}

pub(super) fn plan_of(
    body: &Body,
    index: &BodyIndex,
    id: EntityId,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Plan, KernelError> {
    let edge = body.edge(id).ok_or(KernelError::Degenerate {
        what: "the blend names an edge this body does not have",
    })?;
    let Some(curve) = body.curve(edge.curve) else {
        return Err(refuse(
            "an edge that states no curve has no shape to blend along",
        ));
    };
    if !matches!(curve, CurveDef::Line { .. }) {
        return Err(refuse(
            "this build blends a straight edge or a circular rim; any other curve is outside it",
        ));
    }
    let [first, second] = edge.vertices;
    if first == second {
        return Err(refuse(
            "a closed edge has no end for a blend to run between",
        ));
    }
    let (Some(a), Some(b)) = (body.vertex(first), body.vertex(second)) else {
        return Err(refuse("the edge names a corner the body does not have"));
    };
    let reach = tolerance.linear();
    if curve.point_at(0.0).distance(a.point) > reach
        || curve.point_at(1.0).distance(b.point) > reach
    {
        return Err(refuse(
            "the edge's curve does not run between the corners its own topology names",
        ));
    }
    let length = a.point.distance(b.point);
    if !(length.is_finite() && length > reach) {
        return Err(refuse("an edge of no length has nothing to blend"));
    }
    let direction = (b.point - a.point)
        .normalized()
        .ok_or_else(|| refuse("the edge's two corners state no direction to run a blend along"))?;
    let faces = index.faces_of_edge(id);
    if faces.len() != 2 {
        return Err(refuse(format!(
            "a solid's edge Edge({}) is bounded by exactly two faces, and this one has {}",
            id.value(),
            faces.len()
        )));
    }
    let mut sides: Vec<Side> = Vec::with_capacity(2);
    for &face_id in faces {
        let face = find_face(body, face_id).ok_or(KernelError::Degenerate {
            what: "the edge names a face this body does not have",
        })?;
        let Some(SurfaceDef::Plane { normal, .. }) = body.surface(face.surface) else {
            return Err(refuse(
                "a blend against a curved face is outside this closure: it is built for two planes",
            ));
        };
        let outward = match face.sense {
            Sense::Forward => *normal,
            Sense::Reversed => *normal * -1.0,
        };
        let Some(outward) = outward.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a face beside the blend states no normal",
            });
        };
        let Some(inward) = inward_of(body, face, outward, direction, a.point, b.point) else {
            return Err(refuse(
                "a face beside the blend states no direction into itself, which a blend needs",
            ));
        };
        sides.push(Side {
            face: face_id,
            outward,
            inward,
        });
    }
    // Sorted by face so two plans of one chain name their sides in the same order, which is what
    // makes their cross-sections one curve rather than two that look alike.
    if sides[1].face.value() < sides[0].face.value() {
        sides.swap(0, 1);
    }
    let convex = sides[0].inward.dot(sides[1].outward) < 0.0;
    let (setbacks, centre) = match shape {
        Shape::Chamfer(distance) => ([distance, distance], None),
        Shape::ChamferAsymmetric { face_a, d1, d2 } => {
            let pair = if let Some(fa) = face_a {
                if sides[0].face == fa {
                    [d1, d2]
                } else if sides[1].face == fa {
                    [d2, d1]
                } else {
                    return Err(refuse(format!(
                        "asymmetric chamfer reference Face({}) does not bound Edge({})",
                        fa.value(),
                        id.value()
                    )));
                }
            } else {
                [d1, d2]
            };
            (pair, None)
        }
        Shape::ChamferDistanceAngle {
            face_a,
            distance,
            angle_rad,
        } => {
            let phi = sides[0].inward.dot(sides[1].inward).clamp(-1.0, 1.0).acos();
            let remain = std::f64::consts::PI - phi - angle_rad;
            if remain <= 1e-6 || remain >= std::f64::consts::PI - 1e-6 {
                return Err(refuse(format!(
                    "distance-angle chamfer angle {angle_rad} is incompatible with dihedral angle \
                     {phi} on Edge({})",
                    id.value()
                )));
            }
            let d2 = distance * angle_rad.sin() / remain.sin();
            if !(d2.is_finite() && d2 > 0.0) {
                return Err(refuse(
                    "distance-angle chamfer produced non-positive second setback",
                ));
            }
            let pair = if let Some(fa) = face_a {
                if sides[0].face == fa {
                    [distance, d2]
                } else if sides[1].face == fa {
                    [d2, distance]
                } else {
                    return Err(refuse(format!(
                        "distance-angle chamfer reference Face({}) does not bound Edge({})",
                        fa.value(),
                        id.value()
                    )));
                }
            } else {
                [distance, d2]
            };
            (pair, None)
        }
        Shape::Fillet(radius) => {
            // The ball's centre stands `radius` from each face, on the material's side of a convex
            // edge and in the notch of a concave one: one sign of the same two equations.
            let sign = if convex { -1.0 } else { 1.0 };
            let u = sides[0].inward;
            let v = direction.cross(u);
            let (one, other) = (sides[0].outward, sides[1].outward);
            let matrix = [[one.dot(u), one.dot(v)], [other.dot(u), other.dot(v)]];
            let determinant = matrix[0][0] * matrix[1][1] - matrix[0][1] * matrix[1][0];
            if determinant.abs() <= 1e-12 {
                return Err(refuse(
                    "the two faces beside the edge are parallel, so there is no corner to blend",
                ));
            }
            let wanted = sign * radius;
            let alpha = (wanted * matrix[1][1] - matrix[0][1] * wanted) / determinant;
            let beta = (matrix[0][0] * wanted - wanted * matrix[1][0]) / determinant;
            let offset = u * alpha + v * beta;
            let distance = offset.length();
            let setback = distance * distance - radius * radius;
            if setback <= 0.0 {
                return Err(refuse(
                    "the radius does not fit the corner its two faces make",
                ));
            }
            let setback = setback.sqrt();
            ([setback, setback], Some(a.point + offset))
        }
    };
    if !(setbacks[0].is_finite()
        && setbacks[0] > 0.0
        && setbacks[1].is_finite()
        && setbacks[1] > 0.0)
    {
        return Err(refuse(
            "the setback is nothing, so there is no face left to trim",
        ));
    }
    Ok(Plan {
        edge: id,
        ends: [first, second],
        points: [a.point, b.point],
        direction,
        sides: [sides[0], sides[1]],
        convex,
        setbacks,
        centre,
    })
}

/// The unit direction inside `face` from the edge `from`-`to`, square to it.
///
/// The question is **local**: which side of the edge, right here, is the face? So the answer is
/// read by stepping off the edge's midpoint either way and asking the face's own boundary whether
/// the step landed inside it. Neither a loop's winding (the validator checks that a loop is a chain,
/// not which way round it runs) nor the face's furthest reach on either side of the edge's *line*
/// can answer it — a non-convex face may reach much further on the outer side of a given edge than
/// on its inner one.
pub(super) fn inward_of(
    body: &Body,
    face: &Face,
    outward: Vector3,
    along: Vector3,
    from: Point3,
    to: Point3,
) -> Option<Vector3> {
    let perpendicular = outward.cross(along).normalized()?;
    let frame = frame_of(body, face.id)?;
    let middle = from.midpoint(to);
    let slack = body.tolerance.linear().max(1e-12);
    // The probe must stand clear of the band the inside test calls the boundary, and well inside the
    // face's own extent, or the two steps would give the same answer.
    let mut step = slack * 1024.0;
    let mut low = [f64::INFINITY; 2];
    let mut high = [f64::NEG_INFINITY; 2];
    for loop_ in &face.loops {
        for corner in crate::tessellate::ring_of_loop(body, loop_, body.tolerance) {
            let at = frame.to_2d(corner);
            low = [low[0].min(at.x), low[1].min(at.y)];
            high = [high[0].max(at.x), high[1].max(at.y)];
        }
    }
    if low[0].is_finite() && high[0].is_finite() {
        let extent = (high[0] - low[0]).hypot(high[1] - low[1]);
        if extent > 0.0 {
            step = step.min(extent * 1e-3).max(slack * 32.0);
        }
    }
    for attempt in 0..2 {
        let at = step * 8f64.powi(attempt);
        let inside = inside_face(body, face.id, frame, middle + perpendicular * at, slack);
        let outside = inside_face(body, face.id, frame, middle + perpendicular * -at, slack);
        match (inside, outside) {
            (true, false) => return Some(perpendicular),
            (false, true) => return Some(perpendicular * -1.0),
            _ => {}
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// How each end of a selected edge meets its neighbours.
// ---------------------------------------------------------------------------------------------

/// What an end of a selected edge runs into.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Knot {
    /// One selected edge: the blend stops and cuts the corner of the face the edge runs into.
    Terminal,
    /// One selected edge stopping mid-face at an unblended continuation vertex: closed by a setback cap.
    MidFaceCap,
    /// One selected edge stopping where a curved face meets one side face tangentially along a seam edge.
    TangentCap,
    /// Several selected edges with one cross-section: it serves every blend that ends there.
    Chain,
    /// Three selected edges between three planes: a patch closes the corner.
    Corner,
}

/// A non-planar third face at a straight edge's end vertex that continues one side plane smoothly (`G1`).
#[derive(Clone, Copy)]
pub(super) struct TangentCap {
    /// Index (`0` or `1`) into `Plan::sides` of the side face that `far_face` is tangent to.
    pub(super) tangent_side: usize,
    /// The curved face meeting `sides[tangent_side]` tangentially along `seam_edge`.
    pub(super) far_face: EntityId,
    /// The straight seam edge shared by `sides[tangent_side]` and `far_face` at this vertex.
    pub(super) seam_edge: EntityId,
}

/// The patch a three-or-more-edge corner is closed by.
#[derive(Clone)]
pub(super) struct Corner {
    /// The sphere the corner is part of, for a fillet: its centre, its radius, and its outward sense.
    pub(super) sphere: Option<(Point3, f64, Sense)>,
    /// The point the chamfer planes meet at, for a chamfer.
    pub(super) apex: Option<Point3>,
    /// Whether this fillet corner is a mixed convex/concave setback patch (3 edges).
    pub(super) mixed: bool,
    /// Whether this fillet corner is an `N >= 4`-edge G^1 NURBS setback patch.
    pub(super) n_sided: bool,
}

/// Everything the rebuild reads, worked out once from the plans.
pub(super) struct Model {
    pub(super) knots: BTreeMap<EntityId, Knot>,
    pub(super) corners: BTreeMap<EntityId, Corner>,
    /// Smooth-tangent third-face setback caps keyed by the shared end vertex.
    pub(super) tangent_caps: BTreeMap<EntityId, TangentCap>,
    /// The point a face's boundary moves to at a vertex, keyed by `(face, vertex)`.
    pub(super) anchors: BTreeMap<(u64, u64), Point3>,
    /// The plane frame of each face a blend edits.
    pub(super) frames: BTreeMap<u64, Frame>,
    /// The faces a blend edits.
    pub(super) affected: BTreeSet<u64>,
    /// The corners a blend retires.
    pub(super) retired: BTreeSet<u64>,
}

pub(super) fn model(
    body: &Body,
    index: &BodyIndex,
    plans: &[Plan],
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Model, KernelError> {
    let mut ends: BTreeMap<EntityId, Vec<usize>> = BTreeMap::new();
    for (position, plan) in plans.iter().enumerate() {
        for end in plan.ends {
            let list = ends.entry(end).or_default();
            if !list.contains(&position) {
                list.push(position);
            }
        }
    }
    // Every face touching a retired corner, read once in the body's own order.
    let mut touching: BTreeMap<u64, Vec<EntityId>> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(edge) = body.edge(coedge.edge) else {
                        continue;
                    };
                    for vertex in edge.vertices {
                        if !ends.contains_key(&vertex) {
                            continue;
                        }
                        let list = touching.entry(vertex.value()).or_default();
                        if !list.contains(&face.id) {
                            list.push(face.id);
                        }
                    }
                }
            }
        }
    }

    let reach = tolerance.linear();
    let mut knots: BTreeMap<EntityId, Knot> = BTreeMap::new();
    let mut corners: BTreeMap<EntityId, Corner> = BTreeMap::new();
    let mut tangent_caps: BTreeMap<EntityId, TangentCap> = BTreeMap::new();
    for (&vertex, at) in &ends {
        let Some(point) = body.vertex(vertex).map(|found| found.point) else {
            return Err(refuse("the edge names a corner the body does not have"));
        };
        let faces = touching.get(&vertex.value()).cloned().unwrap_or_default();
        let shared = bodies_of(plans, at, &faces);
        match at.len() {
            1 => {
                let (knot, tcap) =
                    terminal(body, index, &plans[at[0]], &faces, vertex, point, tolerance)?;
                knots.insert(vertex, knot);
                if let Some(cap) = tcap {
                    tangent_caps.insert(vertex, cap);
                }
            }
            2 => {
                one_cross_section(&plans[at[0]], &plans[at[1]], point, reach)?;
                knots.insert(vertex, Knot::Chain);
            }
            3 => {
                let corner = corner_of(body, plans, at, &shared, point, shape)?;
                knots.insert(vertex, Knot::Corner);
                corners.insert(vertex, corner);
            }
            n if n >= 4 => {
                let corner = corner_n_sided_of(body, plans, at, &shared, point, shape, tolerance)?;
                knots.insert(vertex, Knot::Corner);
                corners.insert(vertex, corner);
            }
            _ => {
                return Err(refuse("a corner with zero blended edges cannot be closed"));
            }
        }
    }

    let mut anchors: BTreeMap<(u64, u64), Point3> = BTreeMap::new();
    for (&vertex, at) in &ends {
        let Some(point) = body.vertex(vertex).map(|found| found.point) else {
            continue;
        };
        for &face in touching
            .get(&vertex.value())
            .cloned()
            .unwrap_or_default()
            .iter()
        {
            let carriers: Vec<usize> = at
                .iter()
                .copied()
                .filter(|plan| plans[*plan].side_of(face).is_some())
                .collect();
            let anchor = match carriers.len() {
                0 => continue,
                1 => {
                    let plan = &plans[carriers[0]];
                    let base = trim_point(plan, face, point);
                    if knots.get(&vertex) == Some(&Knot::Terminal) {
                        // Intersect the trim line `base + t * plan.direction` with the transverse end face `far`.
                        let far_id = touching.get(&vertex.value()).and_then(|list| {
                            list.iter().copied().find(|&f| plan.side_of(f).is_none())
                        });
                        if let Some(far_id) = far_id
                            && let Some(far_face) = find_face(body, far_id)
                            && let Some(SurfaceDef::Plane { origin, normal }) =
                                body.surface(far_face.surface)
                            && let Some(n) = normal.normalized()
                        {
                            let denom = plan.direction.dot(n);
                            if denom.abs() > 1e-9 {
                                let t = (*origin - base).dot(n) / denom;
                                base + plan.direction * t
                            } else {
                                base
                            }
                        } else {
                            base
                        }
                    } else {
                        base
                    }
                }
                _ => {
                    let first = trim_point(&plans[carriers[0]], face, point);
                    let second = trim_point(&plans[carriers[1]], face, point);
                    if first.distance(second) <= reach.max(point.distance(first) * 1e-12) {
                        first
                    } else {
                        let frame = frame_of(body, face).ok_or_else(|| {
                            refuse("a blend against a curved face is outside this closure")
                        })?;
                        // The two trim lines are parallel to their own edges, offset along the
                        // face; a corner's two trims meet where those two lines cross.
                        cross_in_frame(
                            frame,
                            first,
                            plans[carriers[0]].direction,
                            second,
                            plans[carriers[1]].direction,
                        )
                        .ok_or_else(|| {
                            refuse(
                                "two trims meet at a corner without crossing, so the patch that \
                                 closes them is outside this closure",
                            )
                        })?
                    }
                }
            };
            anchors.insert((face.value(), vertex.value()), anchor);
        }
    }

    let mut frames: BTreeMap<u64, Frame> = BTreeMap::new();
    let mut affected: BTreeSet<u64> = BTreeSet::new();
    for plan in plans {
        for side in plan.sides {
            affected.insert(side.face.value());
        }
        for end in plan.ends {
            for face in touching.get(&end.value()).cloned().unwrap_or_default() {
                if tangent_caps
                    .get(&end)
                    .is_some_and(|cap| cap.far_face == face)
                {
                    continue;
                }
                affected.insert(face.value());
            }
        }
    }
    for &face in &affected {
        match frame_of(body, EntityId::new(face)) {
            Some(frame) => {
                frames.insert(face, frame);
            }
            None => {
                return Err(refuse(
                    "a face a blend would trim is not a plane, which is outside this closure",
                ));
            }
        }
    }
    // Every trim has to land on the face it trims. A setback longer than the face is a blend that
    // would cut its own boundary in two, and the polygon it leaves is not the shape anybody asked
    // for — so it is refused here rather than built and measured.
    let slack = tolerance.linear() * 16.0;
    for plan in plans {
        for side in plan.sides {
            let Some(frame) = frames.get(&side.face.value()).copied() else {
                continue;
            };
            for vertex in plan.ends {
                let Some(at) = anchors.get(&(side.face.value(), vertex.value())).copied() else {
                    continue;
                };
                if !inside_face(body, side.face, frame, at, slack) {
                    return Err(refuse(
                        "the setback is longer than the face it would trim, so the blend has nowhere to land",
                    ));
                }
            }
        }
    }
    for &vertex in ends.keys() {
        for &face in touching
            .get(&vertex.value())
            .cloned()
            .unwrap_or_default()
            .iter()
        {
            let Some(frame) = frames.get(&face.value()).copied() else {
                continue;
            };
            let Some(at) = anchors.get(&(face.value(), vertex.value())).copied() else {
                continue;
            };
            if !inside_face(body, face, frame, at, slack) {
                return Err(refuse(
                    "the setback is longer than the face it would trim, so the blend has nowhere to land",
                ));
            }
        }
    }
    let retired: BTreeSet<u64> = ends
        .keys()
        .filter(|v| !matches!(knots.get(v), Some(&Knot::MidFaceCap | &Knot::TangentCap)))
        .map(|vertex| vertex.value())
        .collect();
    Ok(Model {
        knots,
        corners,
        tangent_caps,
        anchors,
        frames,
        affected,
        retired,
    })
}

/// The distinct faces the plans at one corner stand between, in the body's own face order.
fn bodies_of(plans: &[Plan], at: &[usize], faces: &[EntityId]) -> Vec<EntityId> {
    let mut gathered: Vec<EntityId> = at
        .iter()
        .flat_map(|plan| plans[*plan].sides.iter().map(|side| side.face))
        .filter(|face| faces.contains(face))
        .collect();
    gathered.sort_by_key(|face| face.value());
    gathered.dedup();
    gathered
}

/// Whether `at` lies on `face`, on its boundary or inside it.
///
/// The ring is the face's own boundary sampled by the tessellator, so this asks the same question a
/// mesher asks, in the face's own parameter plane.
pub(super) fn inside_face(
    body: &Body,
    face_id: EntityId,
    frame: Frame,
    at: Point3,
    slack: f64,
) -> bool {
    let Some(face) = find_face(body, face_id) else {
        return false;
    };
    let point = frame.to_2d(at);
    let mut bounded = false;
    for loop_ in &face.loops {
        let ring: Vec<Point2> = crate::tessellate::ring_of_loop(body, loop_, body.tolerance)
            .into_iter()
            .map(|corner| frame.to_2d(corner))
            .collect();
        if ring.len() < 3 {
            continue;
        }
        let held = inside_ring(&ring, point, slack);
        if loop_.internal {
            if held {
                return false;
            }
        } else if held {
            bounded = true;
        }
    }
    bounded
}

/// Whether a point is inside a ring or on its edge, by crossing number.
fn inside_ring(ring: &[Point2], at: Point2, slack: f64) -> bool {
    for index in 0..ring.len() {
        let (one, other) = (ring[index], ring[(index + 1) % ring.len()]);
        let along = Point2::new(other.x - one.x, other.y - one.y);
        let length = along.x * along.x + along.y * along.y;
        let offset = Point2::new(at.x - one.x, at.y - one.y);
        let t = if length <= 0.0 {
            0.0
        } else {
            ((offset.x * along.x + offset.y * along.y) / length).clamp(0.0, 1.0)
        };
        let nearest = Point2::new(one.x + along.x * t, one.y + along.y * t);
        if nearest.distance(at) <= slack {
            return true;
        }
    }
    let mut inside = false;
    for index in 0..ring.len() {
        let (one, other) = (ring[index], ring[(index + 1) % ring.len()]);
        if (one.y > at.y) != (other.y > at.y) {
            let crossing = one.x + (at.y - one.y) / (other.y - one.y) * (other.x - one.x);
            if crossing > at.x {
                inside = !inside;
            }
        }
    }
    inside
}

/// The point a face's trim moves a vertex to: `setback` along the face from the edge.
pub(super) fn trim_point(plan: &Plan, face: EntityId, vertex: Point3) -> Point3 {
    let side = plan.side_of(face).unwrap_or(0);
    vertex + plan.sides[side].inward * plan.setbacks[side]
}

/// Where the line `first + s*direction` meets `second + t*other`, both inside one face's plane.
pub(super) fn cross_in_frame(
    frame: Frame,
    first: Point3,
    direction: Vector3,
    second: Point3,
    other: Vector3,
) -> Option<Point3> {
    let a = frame.to_2d(first);
    let b = frame.to_2d(second);
    let u = frame.to_2d_direction(direction);
    let v = frame.to_2d_direction(other);
    let determinant = -u.x * v.y + v.x * u.y;
    if determinant.abs() <= 1e-12 {
        return None;
    }
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let s = (-dx * v.y + v.x * dy) / determinant;
    Some(first + direction * s)
}

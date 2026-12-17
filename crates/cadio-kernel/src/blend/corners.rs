use super::*;

/// A terminal end: a three-face corner with a transverse end face, a smooth-tangent curved third
/// face along a seam edge, or a mid-face vertex on a smooth edge where only the two side faces meet.
pub(super) fn terminal(
    body: &Body,
    index: &BodyIndex,
    plan: &Plan,
    faces: &[EntityId],
    vertex: EntityId,
    point: Point3,
    tolerance: Tolerance,
) -> Result<(Knot, Option<TangentCap>), KernelError> {
    if faces.len() == 2 {
        // Mid-face termination: only the two side faces of `plan` meet at `vertex`.
        return Ok((Knot::MidFaceCap, None));
    }
    if faces.len() != 3 {
        return Err(refuse(format!(
            "a blend on Edge({}) stops at Vertex({}) where {} faces meet, which needs vertex \
             geometry this closure refuses",
            plan.edge.value(),
            vertex.value(),
            faces.len()
        )));
    }
    let mut far: Option<EntityId> = None;
    for &face in faces {
        if plan.side_of(face).is_some() {
            continue;
        }
        if far.is_some() {
            return Err(refuse(format!(
                "a blend on Edge({}) stops at Vertex({}) where more than three faces meet, which \
                 needs vertex geometry this closure refuses",
                plan.edge.value(),
                vertex.value()
            )));
        }
        far = Some(face);
    }
    let Some(far) = far else {
        return Err(refuse(format!(
            "a blend on Edge({}) stops at Vertex({}) with no face to cut back, so it has nowhere to end",
            plan.edge.value(),
            vertex.value()
        )));
    };
    let face = find_face(body, far).ok_or(KernelError::Degenerate {
        what: "the edge names a face this body does not have",
    })?;
    let Some(far_surf) = body.surface(face.surface) else {
        return Err(KernelError::Degenerate {
            what: "the face a blend ends against states no surface",
        });
    };
    let SurfaceDef::Plane { origin, normal } = far_surf else {
        if let Some(cap) = try_tangent_cap(
            body, index, plan, vertex, point, far, face, far_surf, tolerance,
        ) {
            return Ok((Knot::TangentCap, Some(cap)));
        }
        return Err(refuse(format!(
            "the face Face({}) that Edge({}) ends against at Vertex({}) is not a plane, which is \
             outside this closure",
            far.value(),
            plan.edge.value(),
            vertex.value()
        )));
    };
    let Some(normal) = normal.normalized() else {
        return Err(KernelError::Degenerate {
            what: "the face a blend ends against states no normal",
        });
    };
    let dot = normal.dot(plan.direction);
    if dot.abs() <= 1e-6 {
        return Err(refuse(format!(
            "the face Face({}) that Edge({}) ends against at Vertex({}) is parallel to the edge \
             (singular vertex), so the blend cannot terminate there",
            far.value(),
            plan.edge.value(),
            vertex.value()
        )));
    }
    // Project trim points onto `far` along `plan.direction` (supports both square and oblique
    // transverse end faces).
    let base0 = point + plan.sides[0].inward * plan.setbacks[0];
    let t0 = (*origin - base0).dot(normal) / dot;
    let first = base0 + plan.direction * t0;
    let base1 = point + plan.sides[1].inward * plan.setbacks[1];
    let t1 = (*origin - base1).dot(normal) / dot;
    let second = base1 + plan.direction * t1;
    let slack = tolerance.linear().max(point.distance(first) * 1e-9);
    if (first - *origin).dot(normal).abs() > slack {
        return Err(refuse(format!(
            "the trim Edge({}) needs at Vertex({}) does not lie on Face({})",
            plan.edge.value(),
            vertex.value(),
            far.value()
        )));
    }
    if plan.convex {
        // A convex blend *cuts* the corner of the face it ends against, so the cross-section it cuts
        // is a run of that face's own boundary — and the material must not carry on past it, or the
        // blend stops in the middle of a face and needs a patch this closure does not build. A
        // concave blend is the other case: it *grows* that face, so its cross-section stands off it.
        let middle = match plan.centre_at(point) {
            Some(centre) => {
                let radius = base0.distance(centre);
                let chord = first.midpoint(second);
                let c_mid = centre + plan.direction * (0.5 * (t0 + t1));
                match (chord - c_mid).normalized() {
                    Some(outward) => {
                        let candidate = c_mid + outward * radius;
                        let tc = (*origin - candidate).dot(normal) / dot;
                        candidate + plan.direction * tc
                    }
                    None => chord,
                }
            }
            None => first.midpoint(second),
        };
        let holds = frame_of(body, far)
            .is_some_and(|frame| inside_face(body, far, frame, middle, tolerance.linear() * 32.0));
        if !holds {
            return Err(refuse(format!(
                "a convex blend on Edge({}) ends at Vertex({}) where the material carries on past \
                 the face Face({}) the edge runs into, which needs a patch at that corner that this \
                 closure does not build",
                plan.edge.value(),
                vertex.value(),
                far.value()
            )));
        }
    }
    Ok((Knot::Terminal, None))
}

pub(super) fn curve_is_straight(curve: &CurveDef, tolerance: Tolerance) -> bool {
    match curve {
        CurveDef::Line { .. } => true,
        CurveDef::Nurbs(nurbs) if nurbs.control.len() >= 2 => {
            let first = nurbs.control[0];
            let last = nurbs.control[nurbs.control.len() - 1];
            let line = line_between(first, last);
            let slack = tolerance.linear() * 16.0;
            nurbs
                .control
                .iter()
                .all(|pt| crate::validate::distance_to_curve(&line, *pt) <= slack)
        }
        _ => false,
    }
}

/// Detect whether a non-planar third face `far` at `vertex` continues one side plane smoothly (`G1`)
/// along a straight seam edge while the other side continues past `vertex`.
#[allow(clippy::too_many_arguments)]
fn try_tangent_cap(
    body: &Body,
    index: &BodyIndex,
    plan: &Plan,
    vertex: EntityId,
    point: Point3,
    far: EntityId,
    far_face: &Face,
    far_surf: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<TangentCap> {
    use crate::surface_eval::SurfaceEval;

    let proj_tol = tolerance.linear().max(1e-5);
    let proj = far_surf
        .closest_point(point, far_face.domain, proj_tol)
        .or_else(|| far_surf.closest_point(point, None, proj_tol))?;
    if proj.distance > proj_tol * 16.0 {
        return None;
    }
    let far_outward = outward_normal_at(far_surf, far_face.sense, proj.u, proj.v)?;
    let ang_tol = tolerance.angular().max(1e-4);
    if far_outward.dot(plan.direction).abs() > ang_tol {
        return None;
    }
    let tangent_side =
        (0..2).find(|&side| far_outward.dot(plan.sides[side].outward) >= 1.0 - ang_tol)?;
    let tangent_face = plan.sides[tangent_side].face;
    let other_face = plan.sides[1 - tangent_side].face;

    let mut seam_edge: Option<EntityId> = None;
    for &eid in index.edges_of_vertex(vertex) {
        if eid == plan.edge {
            continue;
        }
        let faces = index.faces_of_edge(eid);
        if faces.len() != 2 || !faces.contains(&tangent_face) || !faces.contains(&far) {
            continue;
        }
        let edge = body.edge(eid)?;
        if edge.vertices[0] == edge.vertices[1] {
            continue;
        }
        let other_v = if edge.vertices[0] == vertex {
            edge.vertices[1]
        } else if edge.vertices[1] == vertex {
            edge.vertices[0]
        } else {
            continue;
        };
        let other_pt = body.vertex(other_v)?.point;
        let curve = body.curve(edge.curve)?;
        if !curve_is_straight(curve, tolerance) {
            continue;
        }
        let dir = (other_pt - point).normalized()?;
        if dir.dot(plan.sides[tangent_side].inward) < 1.0 - ang_tol {
            continue;
        }
        if point.distance(other_pt) <= plan.setbacks[tangent_side] + tolerance.linear() * 16.0 {
            return None;
        }
        seam_edge = Some(eid);
        break;
    }
    let seam_edge = seam_edge?;

    let away_dir = if vertex == plan.ends[0] {
        plan.direction * -1.0
    } else {
        plan.direction
    };
    let has_continuation = index.edges_of_vertex(vertex).iter().any(|&eid| {
        if eid == plan.edge || eid == seam_edge {
            return false;
        }
        let faces = index.faces_of_edge(eid);
        faces.len() == 2
            && faces.contains(&other_face)
            && faces.contains(&far)
            && tangent_away(body, eid, vertex).is_some_and(|t| t.dot(away_dir) >= 1.0 - ang_tol)
    });
    if !has_continuation {
        return None;
    }

    Some(TangentCap {
        tangent_side,
        far_face: far,
        seam_edge,
    })
}

/// A chain: the two plans at this vertex end on one and the same cross-section.
///
/// The two trims are compared as an **unordered pair of points**, not side by side: a plan's sides
/// are ordered by face identity, and two coplanar faces of one chain can bracket the face they share,
/// so the same cross-section may be named first by one plan and second by the other. What the chain
/// needs is that the two runs are the same two points, and that both edges turn the same way.
pub(super) fn one_cross_section(
    one: &Plan,
    other: &Plan,
    point: Point3,
    reach: f64,
) -> Result<(), KernelError> {
    if one.convex != other.convex {
        return Err(refuse(
            "a blend that is convex on one edge and concave on the next is a chain this closure \
             does not build",
        ));
    }
    let mine = [
        trim_point(one, one.sides[0].face, point),
        trim_point(one, one.sides[1].face, point),
    ];
    let theirs = [
        trim_point(other, other.sides[0].face, point),
        trim_point(other, other.sides[1].face, point),
    ];
    let joined = |a: Point3, b: Point3| a.distance(b) <= reach.max(point.distance(a) * 1e-9);
    let same = (joined(mine[0], theirs[0]) && joined(mine[1], theirs[1]))
        || (joined(mine[0], theirs[1]) && joined(mine[1], theirs[0]));
    if !same {
        return Err(refuse(
            "two blends meet at a corner with different cross-sections, and the patch that joins \
             them is outside this closure",
        ));
    }
    Ok(())
}

/// A three-edge corner: three planes meeting at one vertex (orthogonal or oblique,
/// all-convex, all-concave, or mixed convex/concave).
pub(super) fn corner_of(
    body: &Body,
    plans: &[Plan],
    at: &[usize],
    faces: &[EntityId],
    point: Point3,
    shape: Shape,
) -> Result<Corner, KernelError> {
    if faces.len() != 3 {
        return Err(refuse(
            "three blended edges meet at a corner that does not have three faces, which is \
             outside this closure",
        ));
    }
    let mut outwards: Vec<Vector3> = Vec::with_capacity(3);
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "a blend names a face this body does not have",
            });
        };
        let Some(SurfaceDef::Plane { normal, .. }) = body.surface(found.surface) else {
            return Err(refuse(
                "a blend against a curved face is outside this closure",
            ));
        };
        let outward = match found.sense {
            Sense::Forward => *normal,
            Sense::Reversed => *normal * -1.0,
        };
        let Some(outward) = outward.normalized() else {
            return Err(KernelError::Degenerate {
                what: "a face beside the blend states no normal",
            });
        };
        outwards.push(outward);
    }
    let convex_count = at.iter().filter(|&&plan| plans[plan].convex).count();
    match shape {
        Shape::Fillet(radius) => {
            if convex_count == 3 || convex_count == 0 {
                let (sign, sense) = if convex_count == 3 {
                    (-1.0, Sense::Forward)
                } else {
                    (1.0, Sense::Reversed)
                };
                // Solve `outward_i . x = outward_i . point + sign * radius` for the rolling-ball
                // centre equidistant `∓ radius` from all three support planes (orthogonal or oblique).
                let rows = [
                    [
                        outwards[0].x,
                        outwards[0].y,
                        outwards[0].z,
                        outwards[0].dot(Vector3::from(point)) + sign * radius,
                    ],
                    [
                        outwards[1].x,
                        outwards[1].y,
                        outwards[1].z,
                        outwards[1].dot(Vector3::from(point)) + sign * radius,
                    ],
                    [
                        outwards[2].x,
                        outwards[2].y,
                        outwards[2].z,
                        outwards[2].dot(Vector3::from(point)) + sign * radius,
                    ],
                ];
                let centre = solve3(rows).ok_or_else(|| {
                    refuse(
                        "the three faces at a blended corner are linearly dependent (singular vertex), \
                         so no rolling-ball centre exists",
                    )
                })?;
                Ok(Corner {
                    sphere: Some((centre, radius, sense)),
                    apex: None,
                    mixed: false,
                    n_sided: false,
                })
            } else {
                // Mixed convex/concave 3-edge corner (2 convex + 1 concave or 1 convex + 2 concave):
                // verify the three planes meet at a non-singular vertex and mark for NURBS setback patch.
                let rows = [
                    [outwards[0].x, outwards[0].y, outwards[0].z, 0.0],
                    [outwards[1].x, outwards[1].y, outwards[1].z, 0.0],
                    [outwards[2].x, outwards[2].y, outwards[2].z, 0.0],
                ];
                if solve3(rows).is_none() {
                    return Err(refuse(
                        "the three faces at a mixed blended corner are linearly dependent (singular vertex)",
                    ));
                }
                Ok(Corner {
                    sphere: None,
                    apex: None,
                    mixed: true,
                    n_sided: false,
                })
            }
        }
        Shape::Chamfer(_)
        | Shape::ChamferAsymmetric { .. }
        | Shape::ChamferDistanceAngle { .. } => {
            // The point the three chamfer planes meet at: each holds one plan's two trim lines,
            // which run parallel to its own edge.
            let mut planes: [[f64; 4]; 3] = [[0.0; 4]; 3];
            for (row, &plan) in at.iter().enumerate() {
                let plan = &plans[plan];
                let one = plan.points[0] + plan.sides[0].inward * plan.setbacks[0];
                let other = plan.points[0] + plan.sides[1].inward * plan.setbacks[1];
                let Some(normal) = (other - one).cross(plan.direction).normalized() else {
                    return Err(refuse(
                        "a chamfer at a corner states no plane, so the corner has no setback face",
                    ));
                };
                planes[row] = [normal.x, normal.y, normal.z, normal.dot(Vector3::from(one))];
            }
            let apex = solve3(planes).ok_or_else(|| {
                refuse(
                    "the three chamfer planes at a corner do not meet in one point, so the corner \
                     patch is outside this closure",
                )
            })?;
            Ok(Corner {
                sphere: None,
                apex: Some(apex),
                mixed: false,
                n_sided: false,
            })
        }
    }
}

/// An `N >= 4`-edge corner: verify all `N` incident faces are planar and return an `n_sided` corner
/// (or a single `apex` for symmetric `N`-edge chamfers whose planes meet at one point).
pub(super) fn corner_n_sided_of(
    body: &Body,
    plans: &[Plan],
    at: &[usize],
    faces: &[EntityId],
    _point: Point3,
    shape: Shape,
    tolerance: Tolerance,
) -> Result<Corner, KernelError> {
    if faces.len() < 4 {
        return Err(refuse(
            "an N-sided blended corner needs at least four planar faces meeting at the vertex",
        ));
    }
    for &face in faces {
        let Some(found) = find_face(body, face) else {
            return Err(KernelError::Degenerate {
                what: "a blend names a face this body does not have",
            });
        };
        if !matches!(body.surface(found.surface), Some(SurfaceDef::Plane { .. })) {
            return Err(refuse(
                "a blend against a curved face at an N-sided corner is outside this closure",
            ));
        }
    }
    if shape.is_chamfer() {
        let mut planes: Vec<[f64; 4]> = Vec::with_capacity(at.len());
        for &plan_idx in at {
            let plan = &plans[plan_idx];
            let one = plan.points[0] + plan.sides[0].inward * plan.setbacks[0];
            let other = plan.points[0] + plan.sides[1].inward * plan.setbacks[1];
            let Some(normal) = (other - one).cross(plan.direction).normalized() else {
                return Err(refuse(
                    "a chamfer at an N-sided corner states no plane, so the corner has no setback face",
                ));
            };
            planes.push([normal.x, normal.y, normal.z, normal.dot(Vector3::from(one))]);
        }
        let apex = solve3([planes[0], planes[1], planes[2]]).ok_or_else(|| {
            refuse("the chamfer planes at an N-sided corner do not meet at a common apex")
        })?;
        for row in &planes[3..] {
            let res = (row[0] * apex.x + row[1] * apex.y + row[2] * apex.z - row[3]).abs();
            if res > tolerance.linear() * 64.0 {
                return Err(refuse(
                    "the chamfer planes at an N-sided corner do not meet at a single apex",
                ));
            }
        }
        return Ok(Corner {
            sphere: None,
            apex: Some(apex),
            mixed: false,
            n_sided: false,
        });
    }
    Ok(Corner {
        sphere: None,
        apex: None,
        mixed: false,
        n_sided: true,
    })
}

/// The point three planes `n . x = d` meet at.
pub(super) fn solve3(mut rows: [[f64; 4]; 3]) -> Option<Point3> {
    for column in 0..3 {
        let pivot = (column..3).max_by(|one, other| {
            rows[*one][column]
                .abs()
                .total_cmp(&rows[*other][column].abs())
        })?;
        if rows[pivot][column].abs() <= 1e-12 {
            return None;
        }
        rows.swap(column, pivot);
        for row in 0..3 {
            if row == column {
                continue;
            }
            let factor = rows[row][column] / rows[column][column];
            let pivot_row = rows[column];
            for (cell, value) in rows[row].iter_mut().enumerate().skip(column) {
                *value -= factor * pivot_row[cell];
            }
        }
    }
    Some(Point3::new(
        rows[0][3] / rows[0][0],
        rows[1][3] / rows[1][1],
        rows[2][3] / rows[2][2],
    ))
}

/// Solve a 4x4 linear system `A x = b` via Gaussian elimination with partial pivoting.
pub(super) fn solve4(mut rows: [[f64; 5]; 4]) -> Option<[f64; 4]> {
    for column in 0..4 {
        let pivot = (column..4).max_by(|one, other| {
            rows[*one][column]
                .abs()
                .total_cmp(&rows[*other][column].abs())
        })?;
        if rows[pivot][column].abs() <= 1e-12 {
            return None;
        }
        rows.swap(column, pivot);
        for row in 0..4 {
            if row == column {
                continue;
            }
            let factor = rows[row][column] / rows[column][column];
            let pivot_row = rows[column];
            for (cell, value) in rows[row].iter_mut().enumerate().skip(column) {
                *value -= factor * pivot_row[cell];
            }
        }
    }
    Some([
        rows[0][4] / rows[0][0],
        rows[1][4] / rows[1][1],
        rows[2][4] / rows[2][2],
        rows[3][4] / rows[3][3],
    ])
}

pub(super) fn frame_of(body: &Body, face: EntityId) -> Option<Frame> {
    let found = find_face(body, face)?;
    let Some(SurfaceDef::Plane { origin, normal }) = body.surface(found.surface) else {
        return None;
    };
    Frame::of(*origin, *normal)
}

// ---------------------------------------------------------------------------------------------
// A face's own parameter plane, for the 2D questions its trims ask.
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub(super) struct Frame {
    pub(super) origin: Point3,
    pub(super) normal: Vector3,
    pub(super) right: Vector3,
    pub(super) up: Vector3,
}

impl Frame {
    pub(super) fn of(origin: Point3, normal: Vector3) -> Option<Self> {
        let normal = normal.normalized()?;
        let (right, up) = CurveDef::basis(normal);
        Some(Self {
            origin,
            normal,
            right,
            up,
        })
    }

    pub(super) fn to_2d(self, point: Point3) -> Point2 {
        let offset = point - self.origin;
        Point2::new(offset.dot(self.right), offset.dot(self.up))
    }

    pub(super) fn to_2d_direction(self, direction: Vector3) -> Point2 {
        Point2::new(direction.dot(self.right), direction.dot(self.up))
    }

    pub(super) fn height(self, point: Point3) -> f64 {
        (point - self.origin).dot(self.normal)
    }
}

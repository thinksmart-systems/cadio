use super::offset::{OffsetIncidence, compute_offset_vertex};
use super::*;

// -------------------------------------------------------------------------------------------------
// Planar shelling (convex, general-plane prism, and 3D concave planar)
// -------------------------------------------------------------------------------------------------

pub(super) fn is_convex_planar(body: &Body, tolerance: Tolerance) -> bool {
    let Ok(planes) = planar_half_spaces(body) else {
        return false;
    };
    for vertex in &body.vertices {
        for (origin, outward) in &planes {
            let distance = (Vector3::from(vertex.point) - Vector3::from(*origin)).dot(*outward);
            if distance > tolerance.linear() {
                return false;
            }
        }
    }
    true
}

pub(super) fn planar_half_spaces(body: &Body) -> Result<Vec<(Point3, Vector3)>, KernelError> {
    let mut planes = Vec::new();
    for face in body.shells.iter().flat_map(|s| &s.faces) {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Removal),
                "expected planar face",
            ));
        };
        let outward = if face.sense == Sense::Forward {
            *normal
        } else {
            *normal * -1.0
        };
        planes.push((*origin, outward));
    }
    Ok(planes)
}

pub(super) fn shell_planar_faces(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    if is_convex_planar(body, tolerance) {
        // Bound the cavity by the actual openings. Extending it past the stock
        // can leave a perfectly valid cutter entirely outside a shallow part.
        let mut half_spaces = planar_half_spaces(body)?;
        for (face, (origin, outward)) in body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .zip(&mut half_spaces)
        {
            if !open_set.contains(&face.id) {
                *origin = *origin + *outward * -wall;
            }
        }
        let inner = convex_body(&half_spaces, tolerance, refuse)?;
        return combine_bodies(body, &inner, BooleanOperation::Removal, tolerance);
    }

    // Try single-loop prism in any plane (preserving exact quarter-round reflex corners).
    if let Some(res) = profile_hollow_any_plane(body, wall, open_set, tolerance, refuse) {
        return res;
    }

    // Direct boundary-sewn open shelling handles multi-loop plates with holes and multi-face
    // open polyline sweeps whenever the inward offset stays cleanly inside `body`.
    if let Ok(sewn) = curved_shell_faces(body, open_set, wall, tolerance)
        && validate(&sewn).is_ok()
        && crate::tessellate::tessellate(&sewn, tolerance)
            .is_ok_and(|tris| crate::tessellate::is_closed(&tris))
    {
        return Ok(sewn);
    }

    // General 3D concave planar solid: offset all faces (closed by -wall, open by +wall) and subtract,
    // recovering from local offset self-intersections on thin steps, narrow ribs, and concave corners.
    match concave_planar_shell(body, open_set, wall, tolerance) {
        Ok(shelled) => Ok(shelled),
        Err(err) => {
            trim_offset::shell_with_local_trimming(body, open_set, wall, tolerance).map_err(|_| err)
        }
    }
}

/// Concave 3D planar solid shelling by offsetting closed faces inward and open faces outward,
/// recomputing vertices from incident offset planes, and subtracting the inner solid.
fn concave_planar_shell(
    body: &Body,
    open_set: &BTreeSet<EntityId>,
    wall: f64,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    let mut edits: Vec<(EntityId, SurfaceDef, Sense, Option<Domain>)> =
        Vec::with_capacity(faces.len());
    for face in &faces {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return Err(KernelError::Degenerate {
                what: "expected planar face",
            });
        };
        let outward = if face.sense == Sense::Forward {
            *normal
        } else {
            *normal * -1.0
        };
        let step = if open_set.contains(&face.id) {
            wall
        } else {
            -wall
        };
        let new_origin = *origin + outward * step;
        edits.push((
            face.id,
            SurfaceDef::plane(new_origin, *normal),
            face.sense,
            face.domain,
        ));
    }

    let empty_released = BTreeSet::new();
    let incidence = OffsetIncidence::build(body, &empty_released);
    let mut new_vertex_pts: BTreeMap<EntityId, Point3> = BTreeMap::new();
    for vertex in &body.vertices {
        let pt = compute_offset_vertex(
            body,
            vertex,
            &incidence.faces,
            incidence.for_vertex(vertex.id),
            &edits,
            -wall,
            tolerance,
        )?;
        new_vertex_pts.insert(vertex.id, pt);
    }

    let mut b = SolidAssembler::new(tolerance);
    let mut v_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for vertex in &body.vertices {
        let id = b.add_vertex(new_vertex_pts[&vertex.id]);
        v_map.insert(vertex.id, id);
    }

    let mut e_map: BTreeMap<EntityId, EntityId> = BTreeMap::new();
    for edge in &body.edges {
        let p0 = new_vertex_pts[&edge.vertices[0]];
        let p1 = new_vertex_pts[&edge.vertices[1]];
        if p0.distance(p1) <= tolerance.linear() {
            return Err(KernelError::Degenerate {
                what: "wall is thicker than a feature edge",
            });
        }
        // Check that edge did not flip direction relative to original edge.
        let orig_p0 = req_vertex(body, edge.vertices[0])?;
        let orig_p1 = req_vertex(body, edge.vertices[1])?;
        if (p1 - p0).dot(orig_p1 - orig_p0) <= 0.0 {
            return Err(KernelError::Degenerate {
                what: "wall is thicker than the body somewhere: edge inverted",
            });
        }
        let id = b.add_edge(
            CurveDef::line(p0, p1),
            [v_map[&edge.vertices[0]], v_map[&edge.vertices[1]]],
        );
        e_map.insert(edge.id, id);
    }

    for (idx, face) in faces.iter().enumerate() {
        let loops = offset_loops(&face.loops, &e_map, false);
        b.add_face(edits[idx].1.clone(), edits[idx].2, loops, edits[idx].3);
    }

    let mut inner = b.finish(BodyKind::Solid);
    pcurve::fill_pcurves(&mut inner);
    map_validation(validate(&inner))?;
    combine_bodies(body, &inner, BooleanOperation::Removal, tolerance)
}

// -------------------------------------------------------------------------------------------------
// Convex half-space polyhedron & arbitrary-plane prism erosion (preserved & generalized)
// -------------------------------------------------------------------------------------------------

/// The convex body a set of outward half-spaces shares, as a body the kernel can cut with.
pub(super) fn convex_body(
    half_spaces: &[(Point3, Vector3)],
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Result<Body, KernelError> {
    let count = half_spaces.len();
    if count < 4 {
        return Err(refuse(
            "the hollow needs at least four planes to bound a region, and this body has fewer"
                .to_owned(),
        ));
    }
    let mut points: Vec<Point3> = Vec::new();
    let mut owners: Vec<Vec<usize>> = Vec::new();
    let mut on_plane: Vec<Vec<usize>> = vec![Vec::new(); count];
    for i in 0..count {
        for j in (i + 1)..count {
            for k in (j + 1)..count {
                let Some(point) = intersect_three(half_spaces[i], half_spaces[j], half_spaces[k])
                else {
                    continue;
                };
                let inside = half_spaces.iter().all(|(origin, outward)| {
                    (Vector3::from(point) - Vector3::from(*origin)).dot(*outward)
                        <= tolerance.linear()
                });
                if !inside {
                    continue;
                }
                let existing = points.iter().position(|other| {
                    (Vector3::from(*other) - Vector3::from(point)).length() <= 1e-9
                });
                let index = match existing {
                    Some(index) => index,
                    None => {
                        points.push(point);
                        owners.push(Vec::new());
                        points.len() - 1
                    }
                };
                for plane in [i, j, k] {
                    if !owners[index].contains(&plane) {
                        owners[index].push(plane);
                    }
                }
            }
        }
    }
    if points.len() < 4 {
        return Err(refuse(
            "the wall is thicker than the body somewhere, so the half-spaces it leaves share no \
             region"
                .to_owned(),
        ));
    }
    for (index, owner) in owners.iter().enumerate() {
        for plane in owner {
            on_plane[*plane].push(index);
        }
    }
    let mut faces: Vec<(usize, Vec<usize>)> = Vec::new();
    for plane in 0..count {
        let mut ring: Vec<usize> = on_plane[plane].clone();
        ring.sort_unstable();
        ring.dedup();
        if ring.len() < 3 {
            continue;
        }
        let (_, outward) = half_spaces[plane];
        let centre = ring.iter().fold(Vector3::new(0.0, 0.0, 0.0), |sum, index| {
            sum + Vector3::from(points[*index])
        }) * (1.0 / ring.len() as f64);
        let helper = if outward.z.abs() < 0.9 {
            Vector3::new(0.0, 0.0, 1.0)
        } else {
            Vector3::new(1.0, 0.0, 0.0)
        };
        let right = outward.cross(helper).normalized().unwrap_or(helper);
        let up = outward.cross(right);
        ring.sort_by(|a, b| {
            let one = Vector3::from(points[*a]) - centre;
            let two = Vector3::from(points[*b]) - centre;
            one.dot(up)
                .atan2(one.dot(right))
                .total_cmp(&two.dot(up).atan2(two.dot(right)))
        });
        faces.push((plane, ring));
    }
    if faces.len() < 4 {
        return Err(refuse(
            "the hollow's half-spaces shared no closed region".to_owned(),
        ));
    }
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut vertex_id: Vec<EntityId> = Vec::new();
    for point in &points {
        let id = builder.id();
        vertex_id.push(id);
        vertices.push(Vertex {
            id,
            point: *point,
            tolerance,
        });
    }
    let mut edges: Vec<Edge> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edge_of: BTreeMap<(usize, usize), EntityId> = BTreeMap::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut body_faces: Vec<Face> = Vec::new();
    for (plane, ring) in &faces {
        let (origin, outward) = half_spaces[*plane];
        surfaces.push(SurfaceDef::plane(origin, outward));
        let surface = SurfaceRef(surfaces.len() - 1);
        let mut coedges = Vec::new();
        for step in 0..ring.len() {
            let (a, b) = (ring[step], ring[(step + 1) % ring.len()]);
            let key = if a < b { (a, b) } else { (b, a) };
            let id = match edge_of.get(&key) {
                Some(id) => *id,
                None => {
                    let (from, to) = if a < b {
                        (points[a], points[b])
                    } else {
                        (points[b], points[a])
                    };
                    let delta = Vector3::from(to) - Vector3::from(from);
                    let length = delta.length();
                    curves.push(CurveDef::Line {
                        origin: from,
                        direction: delta.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0)),
                        length,
                    });
                    let id = builder.id();
                    edges.push(Edge {
                        id,
                        curve: CurveRef(curves.len() - 1),
                        vertices: [
                            vertex_id[if a < b { a } else { b }],
                            vertex_id[if a < b { b } else { a }],
                        ],
                        tolerance,
                    });
                    edge_of.insert(key, id);
                    id
                }
            };
            let sense = if a < b {
                Sense::Forward
            } else {
                Sense::Reversed
            };
            coedges.push(Coedge {
                pcurve: None,
                edge: id,
                sense,
            });
        }
        body_faces.push(Face {
            domain: None,
            id: builder.id(),
            surface,
            sense: Sense::Forward,
            loops: vec![Loop {
                internal: false,
                split: None,
                coedges,
            }],
            tolerance,
        });
    }
    let mut body = Body {
        kind: BodyKind::Solid,
        id: builder.id(),
        sweep: None,
        shells: vec![Shell::new(body_faces)],
        edges,
        vertices,
        surfaces,
        curves,
        tolerance,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(body)
}

/// The point three planes share, when they are not parallel.
pub(super) fn intersect_three(
    one: (Point3, Vector3),
    two: (Point3, Vector3),
    three: (Point3, Vector3),
) -> Option<Point3> {
    let (n1, n2, n3) = (one.1, two.1, three.1);
    let cross23 = n2.cross(n3);
    let determinant = n1.dot(cross23);
    if determinant.abs() <= 1e-12 {
        return None;
    }
    let d1 = n1.dot(Vector3::from(one.0));
    let d2 = n2.dot(Vector3::from(two.0));
    let d3 = n3.dot(Vector3::from(three.0));
    let point = (cross23 * d1 + n3.cross(n1) * d2 + n1.cross(n2) * d3) * (1.0 / determinant);
    Some(Point3::new(point.x, point.y, point.z))
}

/// A concave prism's hollow: its cap's own profile moved in by the wall, extruded along the
/// prism's axis (works in any orientation).
fn profile_hollow_any_plane(
    body: &Body,
    wall: f64,
    open_set: &BTreeSet<EntityId>,
    tolerance: Tolerance,
    refuse: &impl Fn(String) -> KernelError,
) -> Option<Result<Body, KernelError>> {
    let faces: Vec<&Face> = body.shells.iter().flat_map(|s| &s.faces).collect();
    if faces.len() < 5 {
        return None;
    }
    // Find a candidate sweep axis from the first pair of parallel opposite-facing planes.
    let mut axis_dir: Option<Vector3> = None;
    for i in 0..faces.len() {
        let Some(SurfaceDef::Plane { normal: ni, .. }) = body.surface(faces[i].surface) else {
            return None;
        };
        let mut parallel_count = 0usize;
        let mut perp_all = true;
        for f in &faces {
            let Some(SurfaceDef::Plane { normal: nj, .. }) = body.surface(f.surface) else {
                return None;
            };
            let dot = ni.dot(*nj).abs();
            if dot > 1.0 - 1e-9 {
                parallel_count += 1;
            } else if dot > 1e-9 {
                perp_all = false;
                break;
            }
        }
        if parallel_count == 2 && perp_all {
            axis_dir = Some(*ni);
            break;
        }
    }
    let ax = axis_dir?;
    let mut caps: Vec<(f64, usize, EntityId)> = Vec::new();
    for (idx, face) in faces.iter().enumerate() {
        let Some(SurfaceDef::Plane { origin, normal }) = body.surface(face.surface) else {
            return None;
        };
        if normal.dot(ax).abs() > 1.0 - 1e-9 {
            caps.push((Vector3::from(*origin).dot(ax), idx, face.id));
        } else if open_set.contains(&face.id) {
            // An open side face cannot be handled by cap-extrusion alone.
            return None;
        }
    }
    if caps.len() != 2 {
        return None;
    }
    caps.sort_by(|a, b| a.0.total_cmp(&b.0));
    let bottom = caps[0].0;
    let top = caps[1].0;
    let cap = faces[caps[0].1];
    let Some(cap_loop) = cap.loops.first() else {
        return Some(Err(refuse(
            "the prism's cap has no loop, so there is no profile to move in".to_owned(),
        )));
    };
    if cap.loops.len() > 1 {
        return None;
    }
    let (right, up) = CurveDef::basis(ax);
    let points = match loop_points_in_basis(body, cap_loop, right, up, tolerance) {
        Ok(points) => points,
        Err(reason) => return Some(Err(refuse(reason))),
    };
    let sagitta = (wall * 1e-3).max(tolerance.linear());
    let raw_profile = erode_profile(&points, wall, sagitta).and_then(|eroded| {
        Profile::polyline(&eroded)
            .ok()
            .filter(|_| !profile_has_local_collapse(&points, &eroded, wall, sagitta))
    });
    let low = if open_set.contains(&caps[0].2) {
        bottom - wall
    } else {
        bottom + wall
    };
    let high = if open_set.contains(&caps[1].2) {
        top + wall
    } else {
        top - wall
    };
    if high - low <= tolerance.linear() {
        return Some(Err(refuse(
            "the wall is thicker than the body: no height is left between the two faces it moves \
             in"
            .to_owned(),
        )));
    }
    let ax_mid = ax * ((low + high) * 0.5);
    let plane_origin = Point3::new(ax_mid.x, ax_mid.y, ax_mid.z);
    let plane = cadio_model::Plane::new(plane_origin, ax, right);
    let half = (high - low) * 0.5;
    if let Some(profile) = raw_profile {
        let inner = match crate::extrude::extrude_on(
            &profile,
            plane,
            crate::Limit::offset(half),
            crate::Limit::offset(half),
            tolerance,
        ) {
            Ok(inner) => inner,
            Err(error) => return Some(Err(error)),
        };
        return Some(combine_bodies(
            body,
            &inner,
            BooleanOperation::Removal,
            tolerance,
        ));
    }
    let Some(trimmed_loops) = trim_offset::erode_profile_trimmed(&points, wall, sagitta) else {
        return Some(Err(refuse(
            "the wall is thicker than the body somewhere: the profile moved in by the wall crosses \
             itself, so no hollow is left"
                .to_owned(),
        )));
    };
    let mut current = body.clone();
    for loop_pts in trimmed_loops {
        let profile = match Profile::polyline(&loop_pts) {
            Ok(profile) => profile,
            Err(error) => {
                return Some(Err(refuse(format!(
                    "the wall is thicker than the body somewhere: the profile moved in by the \
                     wall does not bound a region ({error:?})"
                ))));
            }
        };
        let inner = match crate::extrude::extrude_on(
            &profile,
            plane,
            crate::Limit::offset(half),
            crate::Limit::offset(half),
            tolerance,
        ) {
            Ok(inner) => inner,
            Err(error) => return Some(Err(error)),
        };
        current = match combine_bodies(&current, &inner, BooleanOperation::Removal, tolerance) {
            Ok(next) => next,
            Err(error) => return Some(Err(error)),
        };
    }
    Some(Ok(current))
}

fn profile_has_local_collapse(
    original: &[Point2],
    eroded: &[Point2],
    wall: f64,
    sagitta: f64,
) -> bool {
    if signed_area(eroded) <= 1e-6 * wall * wall {
        return true;
    }
    let tol = (sagitta * 2.5).max(1e-6);
    let n = eroded.len();
    for i in 0..n {
        let a = eroded[i];
        let b = eroded[(i + 1) % n];
        let mid = Point2::new(0.5 * (a.x + b.x), 0.5 * (a.y + b.y));
        // Any offset chord midpoint closer than `wall` to the original boundary signals local
        // self-intersection (thin rib / narrow step) that must be trimmed by `erode_profile_trimmed`.
        let mut best = f64::INFINITY;
        for j in 0..original.len() {
            let p0 = original[j];
            let p1 = original[(j + 1) % original.len()];
            let dx = p1.x - p0.x;
            let dy = p1.y - p0.y;
            let len2 = dx * dx + dy * dy;
            let d = if len2 <= 1e-24 {
                mid.distance(p0)
            } else {
                let t = (((mid.x - p0.x) * dx + (mid.y - p0.y) * dy) / len2).clamp(0.0, 1.0);
                mid.distance(Point2::new(p0.x + dx * t, p0.y + dy * t))
            };
            best = best.min(d);
        }
        if best + tol < wall {
            return true;
        }
    }
    false
}

/// The cap's loop as a 2D polygon in `(right, up)`, arcs walked in chords.
fn loop_points_in_basis(
    body: &Body,
    loop_: &Loop,
    right: Vector3,
    up: Vector3,
    tolerance: Tolerance,
) -> Result<Vec<Point2>, String> {
    let project = |p: Point3| Point2::new(Vector3::from(p).dot(right), Vector3::from(p).dot(up));
    let mut points: Vec<Point2> = Vec::new();
    let mut push = |point: Point2| {
        if points
            .last()
            .is_none_or(|last| (last.x - point.x).abs() > 1e-12 || (last.y - point.y).abs() > 1e-12)
        {
            points.push(point);
        }
    };
    for coedge in &loop_.coedges {
        let edge = body
            .edges
            .iter()
            .find(|edge| edge.id == coedge.edge)
            .ok_or_else(|| "the cap's loop names an edge the body does not have".to_owned())?;
        let curve = body
            .curves
            .get(edge.curve.0)
            .ok_or_else(|| "the cap's loop names a curve the body does not have".to_owned())?;
        let forward = coedge.sense == Sense::Forward;
        match curve {
            CurveDef::Line {
                origin,
                direction,
                length,
            } => {
                let start = if forward {
                    *origin
                } else {
                    *origin + *direction * *length
                };
                push(project(start));
            }
            CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span,
            } => {
                if *radius <= 0.0 {
                    return Err("the cap's profile has an arc of no radius".to_owned());
                }
                let each = if tolerance.linear() >= *radius {
                    std::f64::consts::PI
                } else {
                    2.0 * (1.0 - tolerance.linear() / *radius).acos()
                };
                let sweep = span.abs();
                let steps = ((sweep / each).ceil() as usize).clamp(1, 1024);
                let (from, to) = if forward == (*span > 0.0) {
                    (*start, *start + *span)
                } else {
                    (*start + *span, *start)
                };
                let (cr, cu) = CurveDef::basis(*normal);
                for step in 0..steps {
                    let angle = from + (to - from) * step as f64 / steps as f64;
                    let point = Vector3::from(*centre)
                        + cr * (*radius * angle.cos())
                        + cu * (*radius * angle.sin());
                    push(project(Point3::new(point.x, point.y, point.z)));
                }
            }
            _ => {
                return Err(
                    "the cap's profile has a curve other than a line or an arc, and the hollow \
                     reads only those"
                        .to_owned(),
                );
            }
        }
    }
    if points.len() < 3 {
        return Err("the cap's profile has fewer than three points".to_owned());
    }
    Ok(points)
}

/// A polygon moved in by `wall`: edges move, convex corners meet, reflex corners become an arc
/// walked in chords whose sagitta is under `sagitta`.
fn erode_profile(points: &[Point2], wall: f64, sagitta: f64) -> Option<Vec<Point2>> {
    let mut ring = points.to_vec();
    if signed_area(&ring) < 0.0 {
        ring.reverse();
    }
    let count = ring.len();
    let mut moved: Vec<Point2> = Vec::new();
    for index in 0..count {
        let previous = ring[(index + count - 1) % count];
        let here = ring[index];
        let next = ring[(index + 1) % count];
        let into = unit(previous, here)?;
        let out = unit(here, next)?;
        let left_into = Point2::new(-into.y, into.x);
        let left_out = Point2::new(-out.y, out.x);
        let one = Point2::new(here.x + left_into.x * wall, here.y + left_into.y * wall);
        let two = Point2::new(here.x + left_out.x * wall, here.y + left_out.y * wall);
        let turn = into.x * out.y - into.y * out.x;
        if turn < -1e-12 {
            let from = (one.y - here.y).atan2(one.x - here.x);
            let mut to = (two.y - here.y).atan2(two.x - here.x);
            while to > from {
                to -= std::f64::consts::TAU;
            }
            let sweep = from - to;
            let each = if sagitta >= wall {
                std::f64::consts::PI
            } else {
                2.0 * (1.0 - sagitta / wall).acos()
            };
            let steps = ((sweep / each).ceil() as usize).clamp(1, 64);
            for step in 0..steps {
                let angle = from - sweep * step as f64 / steps as f64;
                moved.push(Point2::new(
                    here.x + wall * angle.cos(),
                    here.y + wall * angle.sin(),
                ));
            }
        } else {
            match meet(one, into, two, out) {
                Some(point) => moved.push(point),
                None => moved.push(one),
            }
        }
    }
    (moved.len() >= 3).then_some(moved)
}

fn signed_area(points: &[Point2]) -> f64 {
    let count = points.len();
    (0..count)
        .map(|index| {
            let here = points[index];
            let next = points[(index + 1) % count];
            here.x * next.y - next.x * here.y
        })
        .sum::<f64>()
        * 0.5
}

fn unit(from: Point2, to: Point2) -> Option<Vector3> {
    let delta = Vector3::new(to.x - from.x, to.y - from.y, 0.0);
    let length = delta.length();
    (length > 1e-12).then(|| delta * (1.0 / length))
}

fn meet(
    one: Point2,
    one_direction: Vector3,
    two: Point2,
    two_direction: Vector3,
) -> Option<Point2> {
    let determinant = one_direction.x * -two_direction.y - one_direction.y * -two_direction.x;
    if determinant.abs() < 1e-12 {
        return None;
    }
    let delta = Point2::new(two.x - one.x, two.y - one.y);
    let along = (delta.x * -two_direction.y - delta.y * -two_direction.x) / determinant;
    Some(Point2::new(
        one.x + one_direction.x * along,
        one.y + one_direction.y * along,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reflex_corner_is_moved_in_as_a_quarter_round() {
        let bracket = [
            (0.0, 0.0),
            (20.0, 0.0),
            (20.0, 4.0),
            (10.0, 4.0),
            (10.0, 8.0),
            (0.0, 8.0),
        ]
        .map(|(x, y)| Point2::new(x, y));
        let eroded = erode_profile(&bracket, 1.5, 1e-9).expect("an inset");
        let area = signed_area(&eroded);
        let expected =
            120.0 - 56.0 * 1.5 + 5.0 * 1.5 * 1.5 - std::f64::consts::PI * 1.5 * 1.5 / 4.0;
        assert!((area - expected).abs() < 0.01, "{area} against {expected}");
    }
}

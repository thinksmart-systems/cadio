use super::*;

/// The two bodies with every rim this build can state, ready for splitting.
///
/// A face that states its whole parameter box and no loop is an untrimmed patch: its box is its
/// boundary. Such a face cannot be imprinted because it has no rim to cross, so the rim its own
/// surface names — the circle a periodic patch closes on — is stated once and shared by the faces
/// that meet along it. Everything else is left as it was.
pub(super) fn prepare_pair(
    a: &Body,
    b: &Body,
    tolerance: Tolerance,
) -> Result<(Prepared, Prepared), KernelError> {
    let mut left = a.clone();
    let mut right = b.clone();
    for body in [&mut left, &mut right] {
        pcurve::fill_pcurves(body);
        close_untrimmed(body, tolerance)?;
        pcurve::fill_pcurves(body);
        subdivide_line_pcurves(body);
        // The UV box can belong to the opposite plane frame on an imported face.
        // In that case the trims, not the stale bounds, determine the new box.
        for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
            if let Some(mut domain) = face.domain
                && let Some(surface) = body.surfaces.get(face.surface.0)
            {
                let (period_u, period_v) = surface.period();
                let mut shifted = false;
                if let Some(period) = period_u
                    && period.is_finite()
                    && period > 0.0
                    && domain.u0.abs() > 2.0 * period
                {
                    let shift = (domain.u0 / period).floor() * period;
                    domain.u0 -= shift;
                    domain.u1 -= shift;
                    shifted = true;
                }
                if let Some(period) = period_v
                    && period.is_finite()
                    && period > 0.0
                    && domain.v0.abs() > 2.0 * period
                {
                    let shift = (domain.v0 / period).floor() * period;
                    domain.v0 -= shift;
                    domain.v1 -= shift;
                    shifted = true;
                }
                if shifted {
                    face.domain = Some(domain);
                }
            }
            if let Some(domain) = face.domain
                && matches!(
                    body.surfaces.get(face.surface.0),
                    Some(SurfaceDef::Plane { .. })
                )
                && face
                    .loops
                    .iter()
                    .flat_map(|l| &l.coedges)
                    .filter_map(|c| c.pcurve.as_ref())
                    .any(|pc| {
                        let p = pc.point_at(0.);
                        p.x < domain.u0 - tolerance.linear()
                            || p.x > domain.u1 + tolerance.linear()
                            || p.y < domain.v0 - tolerance.linear()
                            || p.y > domain.v1 + tolerance.linear()
                    })
            {
                face.domain = None;
            }
        }
        stamp_domains(body, tolerance);
    }
    let prepared = |body: Body| {
        let faces = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .map(|face| face.id)
            .collect();
        Prepared { body, faces }
    };
    Ok((prepared(left), prepared(right)))
}

/// State a straight pcurve as a sampled run rather than one chord.
///
/// A single chord in a periodic chart has no intermediate point, so a walk that closes a loop by
/// sounding each segment's start sees the seam at `0` and then at `0` again instead of at one whole
/// turn. A few points along the same line keep the run where it was stated while letting the chart
/// read its extent.
pub(super) fn subdivide_line_pcurves(body: &mut Body) {
    for face in body.shells.iter_mut().flat_map(|shell| &mut shell.faces) {
        for coedge in face.loops.iter_mut().flat_map(|loop_| &mut loop_.coedges) {
            let Some(PCurve::Line2 { from, to }) = &coedge.pcurve else {
                continue;
            };
            let (from, to) = (*from, *to);
            const STEPS: usize = 8;
            let control: Vec<Point2> = (0..=STEPS)
                .map(|step| {
                    let t = step as f64 / STEPS as f64;
                    Point2::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t)
                })
                .collect();
            let mut knots = vec![0.0, 0.0];
            for step in 1..STEPS {
                knots.push(step as f64 / STEPS as f64);
            }
            knots.extend([1.0, 1.0]);
            if let Ok(curve) =
                cadio_model::NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
            {
                coedge.pcurve = Some(PCurve::Nurbs2(curve));
            }
        }
    }
}

/// State the parameter box of every face that does not: a chart that does not know how far its
/// surface reaches cannot answer where a point is, and a hemisphere's own winding states its half.
pub(super) fn stamp_domains(body: &mut Body, tolerance: Tolerance) {
    let ids: Vec<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .filter(|face| face.domain.is_none())
        .map(|face| face.id)
        .collect();
    for id in ids {
        let Some(face) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == id)
            .cloned()
        else {
            continue;
        };
        let Some(domain) = face_domain(body, &face, tolerance) else {
            continue;
        };
        if let Some(stored) = body
            .shells
            .iter_mut()
            .flat_map(|shell| &mut shell.faces)
            .find(|face| face.id == id)
        {
            stored.domain = Some(domain);
        }
    }
}

pub(super) struct Prepared {
    pub(super) body: Body,
    pub(super) faces: Vec<EntityId>,
}

/// Give an untrimmed periodic patch the rim its own parameter box states.
pub(super) fn close_untrimmed(body: &mut Body, tolerance: Tolerance) -> Result<(), KernelError> {
    let work: Vec<(usize, usize, Face)> = body
        .shells
        .iter()
        .enumerate()
        .flat_map(|(shell, shell_)| {
            shell_
                .faces
                .iter()
                .enumerate()
                .filter(|(_, face)| face.loops.iter().all(|loop_| loop_.coedges.is_empty()))
                .map(move |(face, face_)| (shell, face, face_.clone()))
        })
        .collect();
    if work.is_empty() {
        return Ok(());
    }
    let highest = body
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(body.edges.iter().map(|edge| edge.id.value()))
        .chain(
            body.shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .max()
        .unwrap_or(0);
    let mut builder = Builder::starting_at(highest + 1);
    // The rims this pass already built: an edge is stated once and shared by the faces that use it.
    let mut rims: Vec<(EntityId, CurveDef)> = Vec::new();
    for (shell, face_index, face) in work {
        let Some(domain) = face.domain else {
            return Err(refuse_untrimmed(
                "a face with no loop and no stated parameter box",
            ));
        };
        let Some(surface) = body.surfaces.get(face.surface.0).cloned() else {
            return Err(refuse_untrimmed("a face that names no surface"));
        };
        let rim_curves = closing_rims(&surface, domain, face.sense, tolerance)?;
        if rim_curves.is_empty() {
            return Err(refuse_untrimmed(
                "a periodic patch whose box has no non-degenerate closing rim",
            ));
        }
        let mut loops = Vec::new();
        for (curve, pcurve) in rim_curves {
            let (edge, reused) = match rims
                .iter()
                .find(|(_, stated)| curve_direction(&curve, stated, tolerance).is_some())
            {
                Some((edge, stated)) => {
                    let same = curve_direction(&curve, stated, tolerance) == Some(true);
                    (*edge, Some((same, stated)))
                }
                None => {
                    let start = curve.point_at(0.0);
                    let vertex = builder.id();
                    body.vertices.push(Vertex {
                        id: vertex,
                        point: start,
                        tolerance,
                    });
                    let index = body.curves.len();
                    body.curves.push(curve.clone());
                    let edge = builder.id();
                    body.edges.push(Edge {
                        id: edge,
                        curve: CurveRef(index),
                        vertices: [vertex, vertex],
                        tolerance,
                    });
                    rims.push((edge, curve.clone()));
                    (edge, None)
                }
            };
            let (sense, pcurve) = match reused {
                Some((true, _)) => (Sense::Forward, pcurve),
                Some((false, _)) => (Sense::Reversed, pcurve_reversed(&pcurve)),
                None => (Sense::Forward, pcurve),
            };
            loops.push(Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: Some(pcurve),
                    edge,
                    sense,
                }],
            });
        }
        body.shells[shell].faces[face_index].loops = loops;
    }
    body.vertices.sort_by_key(|vertex| vertex.id.value());
    body.edges.sort_by_key(|edge| edge.id.value());
    Ok(())
}

pub(super) fn refuse_untrimmed(reason: &'static str) -> KernelError {
    KernelError::unsupported(
        Capability::Boolean(BooleanOperation::Union),
        format!("an untrimmed patch needs its boundary stated: {reason}"),
    )
}

/// The surface's own closing period along `u`, or one its two ends agree on within tolerance.
///
/// A translated spline's first and last control rows can differ in the last bits while naming the
/// same circle, which the exact period test refuses. Sampling the two ends is the statement the
/// geometry actually makes.
pub(super) fn surface_period_u(surface: &SurfaceDef, tolerance: Tolerance) -> Option<f64> {
    if let Some(period) = surface.period().0 {
        return Some(period);
    }
    let SurfaceDef::Nurbs(patch) = surface else {
        return None;
    };
    let ([u0, u1], [v0, v1]) = patch.domain();
    let admitted = (tolerance.linear() * 100.0).max(1e-9);
    let closes = (0..=4).all(|step| {
        let v = v0 + (v1 - v0) * step as f64 / 4.0;
        surface
            .eval(u0, v)
            .point
            .distance(surface.eval(u1, v).point)
            <= admitted
    });
    closes.then_some(u1 - u0)
}

/// The rims a periodic parameter box states: the non-degenerate sides of its `v` range.
///
/// A hemisphere patch closes along `u` and opens from the equator to the pole, so its one rim is the
/// equator; a band has two. The 3D curve is stated in closed form when the side is a circle and
/// fitted otherwise, and its pcurve is the parameter line it was built from.
pub(super) fn closing_rims(
    surface: &SurfaceDef,
    domain: Domain,
    _sense: Sense,
    tolerance: Tolerance,
) -> Result<Vec<(CurveDef, PCurve)>, KernelError> {
    let Some(period) = surface_period_u(surface, tolerance) else {
        return Err(refuse_untrimmed(
            "its parameter box is not periodic, so its rim is not one closing curve",
        ));
    };
    let u0 = domain.u0;
    let u1 = u0 + period.abs();
    let mut rims = Vec::new();
    for at_v in [domain.v0, domain.v1] {
        let samples: Vec<Point3> = (0..=16)
            .map(|step| {
                let u = u0 + (u1 - u0) * step as f64 / 16.0;
                surface.eval(u, at_v).point
            })
            .collect();
        let first = samples[0];
        let degenerate = samples
            .iter()
            .all(|point| point.distance(first) <= tolerance.linear() * 10.0);
        if degenerate {
            continue;
        }
        let curve = rim_curve(surface, &samples, u0, u1, at_v, tolerance)?;
        // The direction the rim actually runs, read against the surface's own `u` tangent: the
        // pcurve must travel the same way the 3D curve does (ADR 0037).
        let tangent = curve.point_at(1e-4) - curve.point_at(0.0);
        let du = surface.eval(u0, at_v).du;
        let sign = if tangent.dot(du) >= 0.0 { 1.0 } else { -1.0 };
        let pcurve = PCurve::Line2 {
            from: Point2::new(u0, at_v),
            to: Point2::new(u0 + sign * (u1 - u0), at_v),
        };
        rims.push((curve, pcurve));
    }
    Ok(rims)
}

/// The 3D curve along a parameter side: a circle when the samples are one, a cubic fit otherwise.
pub(super) fn rim_curve(
    surface: &SurfaceDef,
    samples: &[Point3],
    u0: f64,
    u1: f64,
    at_v: f64,
    tolerance: Tolerance,
) -> Result<CurveDef, KernelError> {
    fitted_line(
        &|t| surface.eval(u0 + (u1 - u0) * t, at_v).point,
        tolerance,
        samples,
    )
    .ok_or_else(|| refuse_untrimmed("a parameter side no fit could represent"))
}

/// The curve a parameter line states: a circle when its samples are one, a cubic fit otherwise.
///
/// `samples` are the same line's points taken at even parameters; a caller that has them already
/// passes them rather than evaluating the line twice.
pub(super) fn fitted_line(
    at: &impl Fn(f64) -> Point3,
    tolerance: Tolerance,
    samples: &[Point3],
) -> Option<CurveDef> {
    if samples.len() >= 17
        && let Some((centre, normal, radius)) = circumcircle(samples[0], samples[8], samples[16])
    {
        let admitted = (tolerance.linear() * 100.0).max(radius * 1e-7);
        let on_circle = samples.iter().all(|point| {
            let offset = Vector3::from(*point) - Vector3::from(centre);
            ((offset - normal * offset.dot(normal)).length() - radius).abs()
                + offset.dot(normal).abs()
                <= admitted
        });
        if on_circle {
            let start = CurveDef::angle_of(centre, normal, samples[0]);
            return Some(CurveDef::Circle {
                centre,
                normal,
                radius,
                start,
                span: std::f64::consts::TAU,
            });
        }
    }
    // A line that is neither a straight run nor a circle is the surface's own parameter line, fitted
    // to the tolerance this operation is graded at.
    crate::nurbs_ops::fit_cubic_curve(at, (tolerance.linear() * 0.1).max(1e-12), 128)
        .ok()
        .map(CurveDef::Nurbs)
}

/// A circle through three points, with the normal of the plane they span.
pub(super) fn circumcircle(a: Point3, b: Point3, c: Point3) -> Option<(Point3, Vector3, f64)> {
    let ab = Vector3::from(b) - Vector3::from(a);
    let ac = Vector3::from(c) - Vector3::from(a);
    let normal = ab.cross(ac).normalized()?;
    let along = ab.normalized()?;
    let across = normal.cross(along);
    let (bx, cx, cy) = (ab.length(), ac.dot(along), ac.dot(across));
    if cy.abs() <= f64::MIN_POSITIVE || bx <= f64::MIN_POSITIVE {
        return None;
    }
    let x = bx * 0.5;
    let y = (cx * cx + cy * cy - bx * cx) / (2.0 * cy);
    let centre = a + (along * x + across * y);
    Some((centre, normal, centre.distance(a)))
}

// ---------------------------------------------------------------------------------------------
// Broad phase
// ---------------------------------------------------------------------------------------------

/// Conservative 3D bounding box of every face for broad-phase BVH overlap culling.
///
/// Computed analytically from rim curve bounds and exact interval/convex-hull surface bounds
/// rather than tessellating the entire body at modeling tolerance (which can generate millions
/// of triangles on complex assemblies). Falls back to face tessellation only if a face cannot
/// be bounded analytically.
pub(super) fn face_bounds(
    body: &Body,
    faces: &[EntityId],
    tolerance: Tolerance,
) -> Result<Vec<Aabb3>, KernelError> {
    let mut face_map: BTreeMap<u64, &Face> = BTreeMap::new();
    for shell in &body.shells {
        for face in &shell.faces {
            face_map.insert(face.id.value(), face);
        }
    }
    let pad = tolerance.linear() * 4.0;
    let mut boxes: Vec<Option<Aabb3>> = Vec::with_capacity(faces.len());
    let mut need_mesh = false;
    for &face_id in faces {
        let Some(&face) = face_map.get(&face_id.value()) else {
            boxes.push(None);
            need_mesh = true;
            continue;
        };
        let mut rim_box: Option<Aabb3> = None;
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(edge) = body.edge(coedge.edge) else {
                    continue;
                };
                for vid in edge.vertices {
                    if let Some(v) = body.vertex(vid) {
                        let vb = Aabb3::new(v.point, v.point);
                        rim_box = Some(rim_box.map_or(vb, |acc| acc.union(vb)));
                    }
                }
                if let Some(curve) = body.curve(edge.curve)
                    && let Some(cb) = crate::classify::curve_conservative_bounds(curve, 0.0, 1.0)
                {
                    rim_box = Some(rim_box.map_or(cb, |acc| acc.union(cb)));
                }
            }
        }
        let surface = body.surface(face.surface);
        let combined = match surface {
            Some(SurfaceDef::Plane { .. }) => rim_box,
            Some(surf) => {
                let surf_box = face_domain(body, face, tolerance).and_then(|d| {
                    crate::classify::conservative_surface_bounds(surf, ((d.u0, d.u1), (d.v0, d.v1)))
                });
                match (rim_box, surf_box) {
                    (Some(a), Some(b)) => Some(a.union(b)),
                    (Some(a), None) | (None, Some(a)) => Some(a),
                    (None, None) => None,
                }
            }
            None => rim_box,
        };
        if combined.is_none() {
            need_mesh = true;
        }
        boxes.push(combined);
    }
    if need_mesh {
        let meshed = tessellate::tessellate_faces(body, tolerance)?;
        let mut mesh_boxes: BTreeMap<u64, Aabb3> = BTreeMap::new();
        for (face, triangles) in &meshed {
            let points = triangles
                .iter()
                .flat_map(|triangle| [triangle.a, triangle.b, triangle.c]);
            if let Some(box_) = Aabb3::from_points(points) {
                mesh_boxes.insert(face.value(), box_);
            }
        }
        for (slot, &face_id) in boxes.iter_mut().zip(faces) {
            if slot.is_none() {
                *slot = mesh_boxes.get(&face_id.value()).copied();
            }
        }
    }
    let mut out = Vec::with_capacity(faces.len());
    for (slot, &face_id) in boxes.into_iter().zip(faces) {
        let Some(box_) = slot else {
            return Err(KernelError::unsupported(
                Capability::Boolean(BooleanOperation::Union),
                format!("face {} has no mesh this build can bound", face_id.value()),
            ));
        };
        out.push(box_.expanded(pad));
    }
    Ok(out)
}

pub(super) fn overlapping_pairs(left: &[Aabb3], right: &[Aabb3]) -> Vec<(usize, usize)> {
    let items = |boxes: &[Aabb3]| {
        boxes
            .iter()
            .enumerate()
            .map(|(index, box_)| (index, *box_))
            .collect::<Vec<_>>()
    };
    let tree_left = Bvh::build(&items(left));
    let tree_right = Bvh::build(&items(right));
    tree_left.overlap_pairs(&tree_right)
}

// ---------------------------------------------------------------------------------------------
// Parameter domains
// ---------------------------------------------------------------------------------------------

/// The parameter box an intersection is solved inside.
///
/// A stated domain is used as it stands. A face without one is read from its own rims: a periodic
/// surface turns a whole turn, and the non-periodic direction is bounded by where its rims sit. A
/// rim at one latitude says which side of it the face lies on through its winding — a hemisphere
/// bounded by its equator is the half above or below it, not the whole sphere.
pub(super) fn face_domain(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Domain> {
    if let Some(domain) = face.domain {
        return Some(domain);
    }
    // A closed rectangular trim states its own window even if neither
    // direction spans a complete turn. A reversed wire can describe
    // its complement, so only take the box on the face's material side.
    if let [outer] = face.loops.as_slice()
        && !outer.internal
        && let Some(trim) = crate::classify::periodic_trim(body, face, 0)
        && trim.sense == face.sense
        && let Some(bounds) = trim.rectangle
    {
        return Some(bounds);
    }
    let surface = body.surface(face.surface)?;
    if let Some(bounds) = closed_singly_periodic_bounds(body, face, surface, tolerance) {
        return Some(bounds);
    }
    let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut directed_u = 0.0;
    let mut directed_v = 0.0;
    let mut stated = false;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            else {
                continue;
            };
            stated = true;
            let from = pcurve.point_at(0.0);
            let to = pcurve.point_at(1.0);
            let mut delta_u = to.x - from.x;
            if let Some(period) = surface_period_u(surface, tolerance)
                && delta_u.abs() > period.abs() * 0.75
            {
                delta_u = delta_u.signum() * period.abs();
            }
            let walk = if coedge.sense == Sense::Forward {
                1.0
            } else {
                -1.0
            };
            directed_u += delta_u * walk;
            directed_v += (to.y - from.y) * walk;
            for step in 0..=8 {
                let point = pcurve.point_at(step as f64 / 8.0);
                low.x = low.x.min(point.x);
                low.y = low.y.min(point.y);
                high.x = high.x.max(point.x);
                high.y = high.y.max(point.y);
            }
        }
    }
    if !stated {
        return natural_domain(surface);
    }
    let (period_u, period_v) = surface.period();
    let u0 = low.x;
    let mut u1 = high.x;
    let mut v0 = low.y;
    let mut v1 = high.y;
    if let Some(period) = period_u {
        let width = (u1 - u0).abs();
        if width < period.abs() * 0.75 {
            u1 = u0 + period.abs();
        }
    }
    if (v1 - v0).abs() <= tolerance.linear() {
        // A rim at one latitude: the winding says which side of it the face lies on, and the
        // surface says how far that side reaches.
        let sense = if face.sense == Sense::Forward {
            1.0
        } else {
            -1.0
        };
        let sign_u = if directed_u.abs() > 0.0 {
            directed_u.signum()
        } else {
            1.0
        };
        let sign = if directed_v.abs() > 0.0 {
            directed_v.signum()
        } else {
            sign_u * sense
        };
        let reach = body.extent().max(tolerance.linear() * 100.0);
        match surface {
            SurfaceDef::Sphere { .. } => {
                if sign >= 0.0 {
                    v1 = std::f64::consts::FRAC_PI_2;
                } else {
                    v0 = -std::f64::consts::FRAC_PI_2;
                }
            }
            _ => {
                if sign >= 0.0 {
                    v1 = v0 + reach;
                } else {
                    v0 = v1 - reach;
                }
            }
        }
    }
    if let Some(period) = period_v
        && (v1 - v0).abs() < period.abs() * 0.75
    {
        v1 = v0 + period.abs();
    }
    Some(Domain::new(u0, u1, v0, v1))
}

/// Tight unwrapped parameter bounds for a singly-periodic (`Cylinder` or `Cone`) face whose single
/// outer loop is closed (zero net winding in `u`).
///
/// Partial cylindrical or conical patches (such as 90° fillet blends and corner patches) occupy
/// strictly less than a full turn in `u`. Expanding them to a full `2π` period would cause surface
/// intersection to march across the absent remainder of the cylinder and imprint phantom curves
/// onto the opposing operand.
fn closed_singly_periodic_bounds(
    body: &Body,
    face: &Face,
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<Domain> {
    if !matches!(
        surface,
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. }
    ) {
        return None;
    }
    let (Some(period), None) = surface.period() else {
        return None;
    };
    if !(period.is_finite() && period > 0.0) {
        return None;
    }
    let mut outers = face.loops.iter().filter(|loop_| !loop_.internal);
    let outer = outers.next()?;
    if outers.next().is_some() || outer.coedges.is_empty() {
        return None;
    }
    let ordered = chain_coedges(body, &outer.coedges);
    let mut uv: Vec<Point2> = Vec::new();
    let mut previous_u: Option<f64> = None;
    const STEPS: usize = 16;
    for coedge in &ordered {
        let pcurve = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))?;
        let forward = coedge.sense == Sense::Forward;
        for step in 0..=STEPS {
            let frac = step as f64 / STEPS as f64;
            let t = if forward { frac } else { 1.0 - frac };
            let mut pt = pcurve.point_at(t);
            if let Some(last_u) = previous_u {
                pt.x += ((last_u - pt.x) / period).round() * period;
            }
            previous_u = Some(pt.x);
            if uv
                .last()
                .is_none_or(|last| (last.x - pt.x).abs() > 1e-12 || (last.y - pt.y).abs() > 1e-12)
            {
                uv.push(pt);
            }
        }
    }
    if uv.len() < 3 {
        return None;
    }
    let first = uv[0];
    let last = *uv.last()?;
    let mut u0 = first.x;
    let mut u1 = first.x;
    let mut v0 = first.y;
    let mut v1 = first.y;
    let mut area2 = 0.0;
    for pair in uv.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        u0 = u0.min(b.x);
        u1 = u1.max(b.x);
        v0 = v0.min(b.y);
        v1 = v1.max(b.y);
        area2 += (a.x - first.x) * (b.y - first.y) - (a.y - first.y) * (b.x - first.x);
    }
    let du = u1 - u0;
    let dv = v1 - v0;
    if !(du > tolerance.angular() && dv > tolerance.linear()) {
        return None;
    }
    if du > period + tolerance.angular() {
        return None;
    }
    let v_close_tol = (tolerance.linear() * 100.0).max(dv * 1e-3);
    if (last.x - first.x).abs() > period * 0.25 || (last.y - first.y).abs() > v_close_tol {
        return None;
    }
    if area2.abs() <= 1e-12 * du * dv {
        return None;
    }
    Some(Domain::new(u0, u1, v0, v1))
}

pub(super) fn natural_domain(surface: &SurfaceDef) -> Option<Domain> {
    match surface {
        SurfaceDef::Plane { .. } => None,
        SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. } => {
            Some(Domain::new(0.0, std::f64::consts::TAU, -1.0, 1.0))
        }
        SurfaceDef::Sphere { .. } => Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            -std::f64::consts::FRAC_PI_2,
            std::f64::consts::FRAC_PI_2,
        )),
        SurfaceDef::Torus { .. } => Some(Domain::new(
            0.0,
            std::f64::consts::TAU,
            0.0,
            std::f64::consts::TAU,
        )),
        SurfaceDef::Nurbs(surface) => {
            let ([u0, u1], [v0, v1]) = surface.domain();
            Some(Domain::new(u0, u1, v0, v1))
        }
        SurfaceDef::Extrusion { .. } | SurfaceDef::Revolution { .. } => {
            Some(Domain::new(0.0, 1.0, 0.0, 1.0))
        }
        SurfaceDef::Offset { base, .. } => natural_domain(base),
    }
}

/// SSI clips to parameter boxes. A branch in a corner outside the actual trim
/// must not imprint either operand. Use the midpoint only to pick a separating
/// direction. The entire positive-weight control hull must clear every outer rim.
pub(super) fn outside_trim(
    body: &Body,
    face: &Face,
    domain: Domain,
    branch: &crate::ssi::SsiBranch,
    tolerance: Tolerance,
) -> bool {
    let curve = &branch.curve_3d;
    let [low, high] = curve.domain();
    outside_trim_hull(
        body,
        face,
        domain,
        &curve.control,
        curve.point_at((low + high) * 0.5),
        branch.max_error,
        tolerance,
    )
}

pub(super) fn outside_trim_curve(
    body: &Body,
    face: &Face,
    domain: Domain,
    curve: &cadio_model::CurveDef,
    max_error: f64,
    tolerance: Tolerance,
) -> bool {
    let points = [curve.point_at(0.0), curve.point_at(1.0)];
    outside_trim_hull(
        body,
        face,
        domain,
        &points,
        curve.point_at(0.5),
        max_error,
        tolerance,
    )
}

fn outside_trim_hull(
    body: &Body,
    face: &Face,
    domain: Domain,
    control: &[Point3],
    midpoint: Point3,
    max_error: f64,
    tolerance: Tolerance,
) -> bool {
    let Some(surface @ SurfaceDef::Plane { .. }) = body.surface(face.surface) else {
        return false;
    };
    let origin = surface
        .eval((domain.u0 + domain.u1) * 0.5, (domain.v0 + domain.v1) * 0.5)
        .point;
    let Some(axis) = (midpoint - origin).normalized() else {
        return false;
    };
    let project = |p: Point3| (p - origin).dot(axis);
    let mut bound = f64::NEG_INFINITY;
    for coedge in face
        .loops
        .iter()
        .filter(|rim| !rim.internal)
        .flat_map(|rim| &rim.coedges)
    {
        let Some(edge) = body.edge(coedge.edge) else {
            return false;
        };
        let extent = match body.curve(edge.curve) {
            Some(line @ CurveDef::Line { .. }) => {
                project(line.point_at(0.)).max(project(line.point_at(1.)))
            }
            Some(CurveDef::Circle { centre, radius, .. }) => project(*centre) + radius,
            _ => return false,
        };
        bound = bound.max(extent + edge.tolerance.linear());
    }
    let margin = tolerance.linear().max(face.tolerance.linear()) + max_error;
    bound.is_finite() && control.iter().all(|&p| project(p) > bound + margin)
}

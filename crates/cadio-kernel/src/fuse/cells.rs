use super::*;

// ---------------------------------------------------------------------------------------------
// Cells
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(super) struct CellData {
    pub(super) surface: SurfaceDef,
    pub(super) sense: Sense,
    pub(super) loops: Vec<CellLoop>,
    pub(super) probe: Option<Point3>,
    /// The parameter box the cell is the whole of, when its chart is read as a box.
    ///
    /// A torus and a surface of revolution are meshed**and** integrated over the box their face
    /// states, not over the loops, so a cell of one has to say which piece of the chart it is.
    pub(super) domain: Option<Domain>,
    pub(super) tolerance: Tolerance,
    pub(super) origins: BTreeSet<(Side, EntityId)>,
}

#[derive(Debug, Clone)]
pub(super) struct CellLoop {
    pub(super) internal: bool,
    pub(super) coedges: Vec<CellCoedge>,
}

#[derive(Debug, Clone)]
pub(super) struct CellCoedge {
    pub(super) curve: CurveDef,
    /// The edge's own endpoints, in the curve's direction.
    pub(super) from: Point3,
    pub(super) to: Point3,
    pub(super) pcurve: Option<PCurve>,
    pub(super) sense: Sense,
}

/// A closed section is split into arcs to walk the planar arrangement.
/// Reunite a full turn before sewing it to the opposite periodic boundary.
fn whole_ellipse(
    coedges: &[CellCoedge],
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<CellCoedge> {
    if coedges.len() < 2 || !matches!(surface, SurfaceDef::Plane { .. }) {
        return None;
    }
    let mut turned = 0.;
    let mut section = None;
    for coedge in coedges {
        let CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            span,
            ..
        } = coedge.curve
        else {
            return None;
        };
        let curve = CurveDef::ellipse(centre, normal, x_axis, major, minor);
        if section.as_ref().is_some_and(|s| *s != curve) {
            return None;
        }
        section = Some(curve);
        turned += span * coedge.sense.sign();
    }
    if (turned.abs() - std::f64::consts::TAU).abs() > tolerance.angular() {
        return None;
    }
    let curve = section?;
    let point = curve.point_at(0.);
    Some(CellCoedge {
        from: point,
        to: point,
        pcurve: pcurve::curve_on(surface, &curve),
        curve,
        sense: if turned > 0. {
            Sense::Forward
        } else {
            Sense::Reversed
        },
    })
}

pub(super) fn cell_of(
    side: Side,
    origin: EntityId,
    body: &Body,
    face: &Face,
    probe: Option<Point3>,
) -> CellData {
    let surface = body
        .surface(face.surface)
        .cloned()
        .unwrap_or(SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        });
    let mut loops = Vec::new();
    for loop_ in &face.loops {
        let mut coedges = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = body.curve(edge.curve) else {
                continue;
            };
            let (Some(one), Some(two)) =
                (body.vertex(edge.vertices[0]), body.vertex(edge.vertices[1]))
            else {
                continue;
            };
            coedges.push(CellCoedge {
                curve: curve.clone(),
                from: one.point,
                to: two.point,
                pcurve: coedge
                    .pcurve
                    .clone()
                    .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge)),
                sense: coedge.sense,
            });
        }
        if let Some(section) = whole_ellipse(&coedges, &surface, body.tolerance) {
            coedges = vec![section];
        }
        if !coedges.is_empty() {
            loops.push(CellLoop {
                internal: loop_.internal,
                coedges,
            });
        }
    }
    CellData {
        surface,
        sense: face.sense,
        loops,
        probe,
        domain: face.domain,
        tolerance: face.tolerance,
        origins: BTreeSet::from([(side, origin)]),
    }
}

/// A cylindrical or conical wall cut by non-crossing sections, stated directly as the bands between them.
///
/// A wall's own chart is a rectangle with a doubled seam, and a single closed cut across it is the
/// case the parameter-plane splitter leaves whole. The cut itself already states its height, so the
/// bands are the levels it names, each bounded by one rim at its top and one at its bottom.
pub(super) fn split_band_levels(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    tolerance: Tolerance,
) -> Result<Option<(Body, Vec<EntityId>)>, KernelError> {
    let Some(surface) = body.surface(face.surface) else {
        return Ok(None);
    };
    let axis = match surface {
        SurfaceDef::Cylinder { axis, .. } => axis.normalized(),
        SurfaceDef::Cone { axis, .. } => axis.normalized(),
        _ => None,
    };
    let Some(axis) = axis else {
        return Ok(None);
    };
    let Some(domain) = face.domain else {
        return Ok(None);
    };
    struct LevelCoverage {
        v: f64,
        closed: bool,
        spans: Vec<(f64, f64)>,
    }
    let mut coverage: Vec<LevelCoverage> = Vec::new();
    let mut push_level = |v: f64, closed: bool, span_pair: Option<(f64, f64)>| {
        if let Some(entry) = coverage
            .iter_mut()
            .find(|entry| (entry.v - v).abs() <= 1e-6)
        {
            entry.closed |= closed;
            if let Some(span) = span_pair {
                entry.spans.push(span);
            }
        } else {
            coverage.push(LevelCoverage {
                v,
                closed,
                spans: span_pair.into_iter().collect(),
            });
        }
    };

    // A plane cuts a cylinder at height v + slope · radial_unit.
    // Successive sections bound a band only if ordered on *every* generator.
    let mut sections = Vec::new();
    for cut in cuts {
        if let CurveDef::Ellipse {
            centre,
            normal,
            span,
            ..
        } = cut.curve_3d
        {
            let SurfaceDef::Cylinder { origin, radius, .. } = *surface else {
                return Ok(None);
            };
            let along = normal.dot(axis);
            if !cut.closed
                || span.abs() != std::f64::consts::TAU
                || along.abs() <= tolerance.angular()
                || domain.u1 - domain.u0 < std::f64::consts::TAU - tolerance.angular()
            {
                return Ok(None);
            }
            let v = (centre - origin).dot(axis);
            let slope = (axis - normal * (1. / along)) * radius;
            sections.push((v, slope, Some(&cut.curve_3d)));
            continue;
        }
        let p_start = cut.pcurve.point_at(0.0);
        let p_end = cut.pcurve.point_at(1.0);
        if (p_start.x - p_end.x).abs() <= 1e-6
            && ((p_start.x - domain.u0)
                .rem_euclid(std::f64::consts::TAU)
                .abs()
                <= 1e-4
                || (p_start.x - domain.u1)
                    .rem_euclid(std::f64::consts::TAU)
                    .abs()
                    <= 1e-4)
        {
            continue;
        }
        let is_closed = cut.closed
            || cut
                .curve_3d
                .point_at(0.0)
                .distance(cut.curve_3d.point_at(1.0))
                <= (tolerance.linear() * 100.0).max(1e-6);
        let mut stated: Option<f64> = None;
        for step in 0..=4 {
            let point = cut.pcurve.point_at(step as f64 / 4.0);
            match stated {
                Some(v) if (v - point.y).abs() > (tolerance.linear() * 100.0).max(1e-6) => {
                    return Ok(None);
                }
                _ => stated = Some(point.y),
            }
        }
        let Some(v) = stated else { return Ok(None) };
        if v <= domain.v0 + tolerance.linear() || v >= domain.v1 - tolerance.linear() {
            continue;
        }
        if is_closed {
            push_level(v, true, None);
        } else {
            let u0 = p_start.x.min(p_end.x);
            let u1 = p_start.x.max(p_end.x);
            let span = (u1 - u0).abs();
            if span >= std::f64::consts::TAU - 1e-4 {
                push_level(v, true, None);
            } else if span > 1e-6 {
                let a = u0.rem_euclid(std::f64::consts::TAU);
                let b = a + span;
                if b <= std::f64::consts::TAU {
                    push_level(v, false, Some((a, b)));
                } else {
                    push_level(v, false, Some((a, std::f64::consts::TAU)));
                    push_level(v, false, Some((0.0, b - std::f64::consts::TAU)));
                }
            }
        }
    }

    for mut entry in coverage {
        if !entry.closed {
            if entry.spans.is_empty() {
                return Ok(None);
            }
            entry.spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut merged: Vec<(f64, f64)> = Vec::new();
            for (s, e) in entry.spans {
                if let Some(last) = merged.last_mut()
                    && s <= last.1 + 1e-3
                {
                    last.1 = last.1.max(e);
                } else {
                    merged.push((s, e));
                }
            }
            let covered: f64 = merged.iter().map(|(s, e)| e - s).sum();
            if covered < std::f64::consts::TAU - 1e-3 {
                return Ok(None);
            }
        }
        sections.push((entry.v, Vector3::ZERO, None));
    }
    if sections.is_empty() {
        return Ok(None);
    }
    sections.sort_by(|one, other| one.0.total_cmp(&other.0));
    sections.insert(0, (domain.v0, Vector3::ZERO, None));
    sections.push((domain.v1, Vector3::ZERO, None));
    if sections
        .windows(2)
        .any(|p| p[1].0 - p[0].0 <= (p[1].1 - p[0].1).length() + tolerance.linear())
    {
        return Ok(None);
    }
    let mut builder = Builder::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut faces = Vec::new();
    let mut ids = Vec::new();
    let mut rims = Vec::new();
    for &(v, slope, section) in &sections {
        let Some(curve) = section.cloned().or_else(|| level_circle(surface, v)) else {
            return Ok(None);
        };
        let Some(pcurve) = sampled_pcurve(surface, &curve, tolerance) else {
            return Ok(None);
        };
        let point = curve.point_at(0.0);
        let vertex = builder.id();
        vertices.push(Vertex {
            id: vertex,
            point,
            tolerance,
        });
        let index = curves.len();
        curves.push(curve);
        let edge = builder.id();
        edges.push(Edge {
            id: edge,
            curve: CurveRef(index),
            vertices: [vertex, vertex],
            tolerance,
        });
        rims.push((v, slope.length(), edge, pcurve));
    }
    for pair in rims.windows(2) {
        let (low, low_range, low_edge, low_pcurve) = &pair[0];
        let (high, high_range, high_edge, high_pcurve) = &pair[1];
        let id = builder.id();
        ids.push(id);
        faces.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: face.sense,
            loops: vec![
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: Some(high_pcurve.clone()),
                        edge: *high_edge,
                        sense: Sense::Forward,
                    }],
                },
                Loop {
                    internal: false,
                    split: None,
                    coedges: vec![Coedge {
                        pcurve: Some(low_pcurve.clone()),
                        edge: *low_edge,
                        sense: Sense::Reversed,
                    }],
                },
            ],
            domain: Some(Domain::new(
                domain.u0,
                domain.u1,
                low - low_range,
                high + high_range,
            )),
            tolerance: face.tolerance,
        });
    }
    if faces.is_empty() {
        return Ok(None);
    }

    let mut body = Body {
        kind: BodyKind::Sheet,
        id: builder.id(),
        tolerance,
        sweep: None,
        shells: vec![Shell::new(faces)],
        edges,
        vertices,
        surfaces: vec![surface.clone()],
        curves,
    };
    pcurve::fill_pcurves(&mut body);
    Ok(Some((body, ids)))
}

/// The circle a wall runs at one height.
pub(super) fn level_circle(surface: &SurfaceDef, v: f64) -> Option<CurveDef> {
    let (centre, radius, normal) = match surface {
        SurfaceDef::Cylinder {
            origin,
            axis,
            radius,
        } => {
            let axis = axis.normalized()?;
            (*origin + axis * v, *radius, axis)
        }
        SurfaceDef::Cone { apex, axis, slope } => {
            let axis = axis.normalized()?;
            (*apex + axis * v, (*slope * v).abs(), axis)
        }
        _ => return None,
    };
    let point = canonical_circle_point(centre, normal, radius)?;
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start: CurveDef::angle_of(centre, normal, point),
        span: std::f64::consts::TAU,
    })
}

/// A split cylindrical or conical wall stated as the bands it is.
///
/// The splitter's chart keeps the wall's seam edges, which are chart artefacts: the wall itself is
/// bounded by one rim at each end. Restating each full rim as one closed circle gives the band the
/// two rings its mesher and its mass term ask for, and makes the rim the same single edge the face
/// across the cut states.
pub(super) fn rewrite_band_sheet(sheet: &mut Body, tolerance: Tolerance) {
    // Only an uncut wall — every rim a circle or the two axial seams — may be restated as two
    // rings. A face carrying a solved intersection arc (or a seam curve) keeps the splitter's
    // own loops: rewriting it would throw its trims away and put the whole wall back.
    let cut = sheet.shells[0].faces.iter().any(|face| {
        face.loops
            .iter()
            .flat_map(|loop_| &loop_.coedges)
            .any(|coedge| {
                sheet
                    .edge(coedge.edge)
                    .and_then(|edge| sheet.curve(edge.curve))
                    .is_some_and(|curve| {
                        matches!(
                            curve,
                            CurveDef::Nurbs(_)
                                | CurveDef::CylinderSeam { .. }
                                | CurveDef::Ellipse { .. }
                        )
                    })
            })
    });
    if cut {
        return;
    }
    let Some(surface) = sheet.surfaces.first().cloned() else {
        return;
    };
    let axis = match &surface {
        SurfaceDef::Cylinder { axis, .. } => axis.normalized(),
        SurfaceDef::Cone { axis, .. } => axis.normalized(),
        _ => None,
    };
    let Some(axis) = axis else {
        return;
    };
    let highest = sheet
        .vertices
        .iter()
        .map(|vertex| vertex.id.value())
        .chain(sheet.edges.iter().map(|edge| edge.id.value()))
        .chain(
            sheet
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .map(|face| face.id.value()),
        )
        .max()
        .unwrap_or(0);
    let mut builder = Builder::starting_at(highest + 1);
    for face_index in 0..sheet.shells[0].faces.len() {
        let face = sheet.shells[0].faces[face_index].clone();
        let mut groups: Vec<(f64, Vec<&Coedge>, f64, f64)> = Vec::new();
        let mut whole = true;
        for loop_ in &face.loops {
            for coedge in &loop_.coedges {
                let Some(edge) = sheet.edge(coedge.edge) else {
                    whole = false;
                    break;
                };
                let Some(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    ..
                }) = sheet.curve(edge.curve).cloned()
                else {
                    // A seam or spline on the wall: not a rim of the band.
                    continue;
                };
                let along = Vector3::from(centre).dot(axis);
                let span = match sheet.curve(edge.curve) {
                    Some(CurveDef::Circle { span, .. }) => span.abs(),
                    _ => 0.0,
                };
                match groups
                    .iter_mut()
                    .find(|(height, _, _, _)| (*height - along).abs() <= 1e-9)
                {
                    Some((_, arcs, total, _)) => {
                        arcs.push(coedge);
                        *total += span;
                    }
                    None => groups.push((along, vec![coedge], span, radius)),
                }
                let _ = normal;
            }
        }
        if groups.len() != 2
            || !whole
            || groups
                .iter()
                .any(|(_, _, total, _)| (total - std::f64::consts::TAU).abs() > 1e-6)
        {
            continue;
        }
        let mut loops = Vec::new();
        for (_, arcs, _, radius) in &groups {
            // The rim the arcs make: one circle, stated from the same point both faces use.
            let Some(first) = arcs.first() else {
                continue;
            };
            let Some(edge) = sheet.edge(first.edge) else {
                continue;
            };
            let Some(CurveDef::Circle { centre, normal, .. }) = sheet.curve(edge.curve).cloned()
            else {
                continue;
            };
            let _ = radius;
            let Some(point) = canonical_circle_point(centre, normal, *radius) else {
                continue;
            };
            let circle = CurveDef::Circle {
                centre,
                normal,
                radius: *radius,
                start: CurveDef::angle_of(centre, normal, point),
                span: std::f64::consts::TAU,
            };
            let Some(pcurve) = sampled_pcurve(&surface, &circle, tolerance) else {
                continue;
            };
            let vertex = builder.id();
            sheet.vertices.push(Vertex {
                id: vertex,
                point,
                tolerance,
            });
            let curve_index = sheet.curves.len();
            sheet.curves.push(circle);
            let edge = builder.id();
            sheet.edges.push(Edge {
                id: edge,
                curve: CurveRef(curve_index),
                vertices: [vertex, vertex],
                tolerance,
            });
            loops.push(Loop {
                internal: false,
                split: None,
                coedges: vec![Coedge {
                    pcurve: Some(pcurve),
                    edge,
                    sense: Sense::Forward,
                }],
            });
        }
        if loops.len() == 2 {
            sheet.shells[0].faces[face_index].loops = loops;
        }
    }
    sheet.vertices.sort_by_key(|vertex| vertex.id.value());
    sheet.edges.sort_by_key(|edge| edge.id.value());
}

/// The cut as the circle it lies on, when it lies on one.
///
/// A sphere–sphere or plane–cylinder crossing is an exact circle, and the march states it as a fitted
/// spline. Stating the circle itself is not a cosmetic change: a cap bounded by circular arcs is a
/// cap the mass properties answer in closed form, while the same cap bounded by a spline is a patch
/// they can only sample.
pub(super) fn exact_cut(
    body: &Body,
    face: &Face,
    cut: &SplitCurve,
    tolerance: Tolerance,
) -> Option<SplitCurve> {
    let surface = body.surface(face.surface)?;
    if matches!(surface, SurfaceDef::Nurbs(_)) {
        return None;
    }
    let analytical_or_sampled = |curve: &CurveDef| {
        pcurve::curve_on(surface, curve)
            .filter(|pc| pcurve::agrees(surface, curve, pc, tolerance.linear()))
            .or_else(|| sampled_pcurve(surface, curve, tolerance))
    };
    // A cut that is one circle is restated as that circle, so the faces either side of it share an
    // exact arc rather than two samplings of it.
    if let Some(curve) = circle_restatement(cut, tolerance) {
        let closed = cut.closed
            || matches!(
                curve,
                CurveDef::Circle { span, .. }
                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-6
            );
        let pcurve = analytical_or_sampled(&curve)?;
        return Some(SplitCurve::new(curve, pcurve, closed));
    }
    // A cut that is not one circle is restated on **this** face's chart: a cut stated against the
    // surface across it is a curve and a pcurve that do not agree here, and this is where the face's
    // own statement of it is made. The branch's own spline already agrees where it was built on
    // this face; keeping it preserves the shared parameterization across seam patches.
    if pcurve::agrees(surface, &cut.curve_3d, &cut.pcurve, tolerance.linear()) {
        return Some(cut.clone());
    }
    let pcurve = analytical_or_sampled(&cut.curve_3d)?;
    Some(SplitCurve::new(cut.curve_3d.clone(), pcurve, cut.closed))
}

/// The cut restated as the one circle it lies on, when it does.
pub(super) fn circle_restatement(cut: &SplitCurve, tolerance: Tolerance) -> Option<CurveDef> {
    if matches!(cut.curve_3d, CurveDef::Ellipse { .. }) {
        return None;
    }
    if matches!(cut.curve_3d, CurveDef::Circle { .. }) {
        return Some(cut.curve_3d.clone());
    }
    circular_arc(cut, tolerance, None)
}

/// Use the march to delimit the arc. When the supports determine its circle
/// exactly, avoid fitting another circle through three interpolated points.
pub(super) fn circular_arc(
    cut: &SplitCurve,
    tolerance: Tolerance,
    section: Option<crate::intersect::SectionCircle>,
) -> Option<CurveDef> {
    const STEPS: usize = 24;
    let samples: Vec<Point3> = (0..=STEPS)
        .map(|step| cut.curve_3d.point_at(step as f64 / STEPS as f64))
        .collect();
    let (centre, normal, radius) = match section {
        Some(s) => (s.centre, s.normal, s.radius),
        None => circumcircle(samples[0], samples[STEPS / 3], samples[2 * STEPS / 3])?,
    };
    // Three points that are nearly in line name a circle of absurd radius, and a check admitted to
    // `radius * 1e-6` then admits everything. A cut is a circle only when the circle is the size of
    // the cut: one much wider than the samples' own extent is a straight line wearing a centre.
    let extent = samples
        .iter()
        .map(|point| point.distance(samples[0]))
        .fold(0.0_f64, f64::max)
        .max(samples[0].distance(samples[STEPS]));
    if extent <= tolerance.linear() || radius > extent * 1e3 {
        return None;
    }
    let admitted = (tolerance.linear() * 100.0).max(extent * 1e-6);
    if !samples
        .iter()
        .all(|point| on_circle(*point, centre, normal, radius, admitted))
    {
        return None;
    }
    let start = CurveDef::angle_of(centre, normal, samples[0]);
    let mut total = 0.0;
    let mut previous = start;
    for point in &samples[1..] {
        let angle = CurveDef::angle_of(centre, normal, *point);
        let mut delta = angle - previous;
        while delta > std::f64::consts::PI {
            delta -= std::f64::consts::TAU;
        }
        while delta < -std::f64::consts::PI {
            delta += std::f64::consts::TAU;
        }
        total += delta;
        previous = angle;
    }
    // The flag says the cut closes, and the samples say how far it actually runs: a crossing
    // clipped to one face of a periodic surface is a piece of the circle it lies on, not the whole
    // of it, and filling in the rest would cut material the face does not have.
    let closes_3d = samples[0].distance(samples[STEPS]) <= admitted;
    let span = if (cut.closed || closes_3d) && (total.abs() - std::f64::consts::TAU).abs() <= 0.1 {
        total.signum() * std::f64::consts::TAU
    } else {
        total
    };
    // A cut shorter than the body's own tolerance cuts nothing, whatever arc it stands on.
    if !span.is_finite() || radius * span.abs() <= tolerance.linear() {
        return None;
    }
    Some(CurveDef::Circle {
        centre,
        normal,
        radius,
        start,
        span,
    })
}

/// The parameter-plane image of a curve, sampled where it agrees and stated as a degree-1 spline.
///
/// A sampled pcurve is judged at its own vertices (docs/adr/0037), and each vertex here is the exact
/// parameter of a point on the surface, so the statement is exact rather than a fit. A chart whose
/// evaluator wraps is unwrapped along the run, which is what that chart reads; a clamped patch
/// states each vertex inside its box, so its run jumps where the rim crosses the seam.
pub(super) fn sampled_pcurve(
    surface: &SurfaceDef,
    curve: &CurveDef,
    tolerance: Tolerance,
) -> Option<PCurve> {
    const STEPS: usize = 32;
    let period = surface_period_u(surface, tolerance);
    // A chart the evaluator wraps reads a run past its own end; a clamped patch reads the end as
    // the boundary row, so its run stays inside the box and jumps at the seam. Which of the two
    // this is, is the evaluator's own statement of its period, not the geometry's closure.
    let wraps = crate::surface_eval::SurfaceEval::period(surface)
        .0
        .is_some();
    let mut control: Vec<Point2> = Vec::with_capacity(STEPS + 1);
    let mut previous: Option<f64> = None;
    for step in 0..=STEPS {
        let point = curve.point_at(step as f64 / STEPS as f64);
        let (u, v) = match pcurve::parameters(surface, point) {
            Some(parameters) => parameters,
            None => surface.invert(point, None, (tolerance.linear() * 0.1).max(1e-12))?,
        };
        let u = match (period, previous) {
            (Some(period), Some(previous)) if wraps => {
                let mut u = u;
                while u - previous > period * 0.5 {
                    u -= period;
                }
                while previous - u > period * 0.5 {
                    u += period;
                }
                u
            }
            _ => u,
        };
        previous = Some(u);
        control.push(Point2::new(u, v));
    }
    let mut knots = vec![0.0, 0.0];
    for step in 1..STEPS {
        knots.push(step as f64 / STEPS as f64);
    }
    knots.extend([1.0, 1.0]);
    cadio_model::NurbsCurve2::new(1, control, vec![1.0; STEPS + 1], knots)
        .ok()
        .map(PCurve::Nurbs2)
}

/// Restate every free-form cell the right way up.
///
/// A clamped patch's own frame is not always the material's outward side: a ball's down hemisphere is
/// written with its meridian running downward, so its face says `Reversed` while the geometry is the
/// same sphere. Reparameterising that patch as `v → v0 + v1 − v` states the same points with the
/// frame on the material's side, and the face then says `Forward` like every other. Nothing about
/// the body changes; what changes is that no reader has to carry a second sign for it.
pub(super) fn upright_frames(cells: Vec<CellData>) -> Vec<CellData> {
    cells
        .into_iter()
        .map(|cell| {
            if cell.sense != Sense::Reversed {
                return cell;
            }
            let SurfaceDef::Nurbs(patch) = &cell.surface else {
                return cell;
            };
            let ([_, _], [v0, v1]) = patch.domain();
            let mut control: Vec<Vec<Point3>> = patch.control.clone();
            let mut weights: Vec<Vec<f64>> = patch.weights.clone();
            for row in &mut control {
                row.reverse();
            }
            for row in &mut weights {
                row.reverse();
            }
            let knots_v: Vec<f64> = patch
                .knots_v
                .iter()
                .rev()
                .map(|knot| v0 + v1 - knot)
                .collect();
            let Some(flipped) = cadio_model::nurbs::NurbsSurface::new(
                patch.degree_u,
                patch.degree_v,
                control,
                weights,
                patch.knots_u.clone(),
                knots_v,
            )
            .ok() else {
                return cell;
            };
            // Every rim is restated the same way the patch was.
            let mut turned = Vec::with_capacity(cell.loops.len());
            for loop_ in &cell.loops {
                let mut coedges = Vec::with_capacity(loop_.coedges.len());
                for coedge in &loop_.coedges {
                    let pcurve = match coedge.pcurve.as_ref() {
                        Some(stated) => match pcurve_flipped_v(stated, v0, v1) {
                            Some(flipped) => Some(flipped),
                            None => return cell,
                        },
                        None => None,
                    };
                    coedges.push(CellCoedge {
                        curve: coedge.curve.clone(),
                        from: coedge.from,
                        to: coedge.to,
                        pcurve,
                        sense: coedge.sense,
                    });
                }
                turned.push(CellLoop {
                    internal: loop_.internal,
                    coedges,
                });
            }
            CellData {
                surface: SurfaceDef::Nurbs(Box::new(flipped)),
                sense: Sense::Forward,
                loops: turned,
                probe: cell.probe,
                domain: cell.domain,
                tolerance: cell.tolerance,
                origins: cell.origins,
            }
        })
        .collect()
}

/// The same pcurve with its `v` read the other way: `v → v0 + v1 − v`.
pub(super) fn pcurve_flipped_v(pcurve: &PCurve, v0: f64, v1: f64) -> Option<PCurve> {
    let flip = |point: Point2| Point2::new(point.x, v0 + v1 - point.y);
    match pcurve {
        PCurve::Line2 { from, to } => Some(PCurve::Line2 {
            from: flip(*from),
            to: flip(*to),
        }),
        PCurve::Nurbs2(spline) => Some(PCurve::Nurbs2(cadio_model::NurbsCurve2 {
            degree: spline.degree,
            control: spline.control.iter().map(|point| flip(*point)).collect(),
            weights: spline.weights.clone(),
            knots: spline.knots.clone(),
        })),
        // A circle or an ellipse in the parameters would have to be re-swept rather than reflected,
        // and a clamped patch states neither: the image of a rim on it is a run of samples.
        PCurve::Circle2 { .. } | PCurve::Ellipse2 { .. } => None,
    }
}

/// Join cells that lie on one surface and share one rim.
///
/// Two hemispheres of one sphere kept by a boolean are one cap, and stating them as one face is what
/// lets the cap's boundary be the ring it is: a mass property, a tessellator and a reader all see the
/// cap rather than two pieces of it.
pub(super) fn merge_cells(mut cells: Vec<CellData>, tolerance: Tolerance) -> Vec<CellData> {
    loop {
        let mut found: Option<(usize, usize, usize, usize)> = None;
        'scan: for one in 0..cells.len() {
            for other in one + 1..cells.len() {
                if cells[one].surface != cells[other].surface
                    || cells[one].sense != cells[other].sense
                    || cells[one].loops.len() != 1
                    || cells[other].loops.len() != 1
                    // A cell that states the box it is the whole of cannot become part of a
                    // larger one: the merged region is not a box, and the chart reads the box.
                    || cells[one].domain.is_some()
                    || cells[other].domain.is_some()
                {
                    continue;
                }
                let mut shared = Vec::new();
                for (a, first) in cells[one].loops[0].coedges.iter().enumerate() {
                    for (b, second) in cells[other].loops[0].coedges.iter().enumerate() {
                        if same_coedge(first, second, tolerance) {
                            shared.push((a, b));
                        }
                    }
                }
                if shared.len() == 1 {
                    found = Some((one, other, shared[0].0, shared[0].1));
                    break 'scan;
                }
            }
        }
        let Some((one, other, at_one, at_other)) = found else {
            break;
        };
        let first = cells[one].loops[0].coedges.clone();
        let second = cells[other].loops[0].coedges.clone();
        let mut joined = Vec::with_capacity(first.len() + second.len() - 2);
        let count = second.len();
        for step in 1..count {
            joined.push(second[(at_other + step) % count].clone());
        }
        let count = first.len();
        for step in 1..count {
            joined.push(first[(at_one + step) % count].clone());
        }
        cells[one].loops[0].coedges = joined;
        let merged_origins = cells[other].origins.clone();
        cells[one].origins.extend(merged_origins);
        cells.remove(other);
    }
    cells
}

/// Split a spherical cell that covers the **far** side of its ring into a belt and a near cap.
///
/// The closed form's cap term names the near side of a ring. The far side is the same sphere with
/// the other winding, and it is a belt from the ring to the ring's mirror through the sphere's
/// centre plus the cap beyond that mirror. Both are regions the mass properties state in closed
/// form, and the two rims are the same circle walked from the same point, so the belt's own vertex
/// distance is exactly the axial span its term asks for.
pub(super) fn split_far_caps(cells: Vec<CellData>, tolerance: Tolerance) -> Vec<CellData> {
    let mut out = Vec::with_capacity(cells.len());
    for cell in cells {
        let SurfaceDef::Sphere { centre, radius } = cell.surface.clone() else {
            out.push(cell);
            continue;
        };
        let _ = radius;
        if cell.loops.len() != 1 || cell.loops[0].coedges.is_empty() {
            out.push(cell);
            continue;
        }
        let Some(CurveDef::Circle {
            centre: ring_centre,
            radius: ring_radius,
            ..
        }) = Some(cell.loops[0].coedges[0].curve.clone())
        else {
            out.push(cell);
            continue;
        };
        let ring = cell_ring(&cell, tolerance);
        if ring.len() < 3 {
            out.push(cell);
            continue;
        }
        let offset = Vector3::from(ring_centre) - Vector3::from(centre);
        let Some(axis) = offset.normalized() else {
            out.push(cell);
            continue;
        };
        let mut area = Vector3::new(0.0, 0.0, 0.0);
        for index in 0..ring.len() {
            let one = Vector3::from(ring[index]) - Vector3::from(centre);
            let two = Vector3::from(ring[(index + 1) % ring.len()]) - Vector3::from(centre);
            area = area + one.cross(two);
        }
        if area.dot(axis) * cell.sense.sign() >= 0.0 {
            out.push(cell);
            continue;
        }
        // The ring's mirror through the sphere's centre: the same radius, the opposite side.
        let axial = (Vector3::from(ring_centre) - Vector3::from(centre)).dot(axis);
        let mirror_centre = centre + axis * -axial;
        let Some(witness) = canonical_circle_point(ring_centre, axis, ring_radius) else {
            out.push(cell);
            continue;
        };
        let mirror_point =
            witness + axis * (-2.0 * (Vector3::from(witness) - Vector3::from(centre)).dot(axis));
        let outward = axis * -1.0;
        let start = CurveDef::angle_of(mirror_centre, outward, mirror_point);
        let circle = CurveDef::Circle {
            centre: mirror_centre,
            normal: outward,
            radius: ring_radius,
            start,
            span: std::f64::consts::TAU,
        };
        let Some(pcurve) = sampled_pcurve(&cell.surface, &circle, tolerance) else {
            out.push(cell);
            continue;
        };
        let mirror = CellCoedge {
            curve: circle,
            from: mirror_point,
            to: mirror_point,
            pcurve: Some(pcurve),
            sense: Sense::Forward,
        };
        let mut belt = cell.clone();
        belt.loops.push(CellLoop {
            internal: false,
            coedges: vec![CellCoedge {
                sense: Sense::Reversed,
                ..mirror.clone()
            }],
        });
        let cap = CellData {
            surface: cell.surface.clone(),
            sense: cell.sense,
            loops: vec![CellLoop {
                internal: false,
                coedges: vec![mirror],
            }],
            probe: None,
            domain: None,
            tolerance: cell.tolerance,
            origins: cell.origins.clone(),
        };
        out.push(belt);
        out.push(cap);
    }
    out
}

/// The point of a circle a whole ring is stated from: fixed by the circle's own frame, so two faces
/// on the same rim name the same vertex whatever order their loops happened to walk.
pub(super) fn canonical_circle_point(centre: Point3, axis: Vector3, radius: f64) -> Option<Point3> {
    let axis = axis.normalized()?;
    let reference = if axis.dot(Vector3::new(0.0, 1.0, 0.0)).abs() < 0.9 {
        Vector3::new(0.0, 1.0, 0.0)
    } else {
        Vector3::new(1.0, 0.0, 0.0)
    };
    let across = (reference - axis * reference.dot(axis)).normalized()?;
    Some(centre + across * radius)
}

/// One cell's outer boundary as a ring of points, in the direction its coedges walk it.
pub(super) fn cell_ring(cell: &CellData, tolerance: Tolerance) -> Vec<Point3> {
    let mut points = Vec::new();
    let Some(loop_) = cell.loops.first() else {
        return points;
    };
    for coedge in &loop_.coedges {
        const STEPS: usize = 16;
        let parameters: Vec<f64> = if coedge.sense == Sense::Forward {
            (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
        } else {
            (0..=STEPS)
                .rev()
                .map(|step| step as f64 / STEPS as f64)
                .collect()
        };
        for t in parameters {
            let point = coedge.curve.point_at(t);
            if points
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear())
            {
                points.push(point);
            }
        }
    }
    points
}

/// Whether two cells' coedges are the same rim: the same run of the same curve.
pub(super) fn same_coedge(one: &CellCoedge, other: &CellCoedge, tolerance: Tolerance) -> bool {
    let near = |a: Point3, b: Point3| a.distance(b) <= (tolerance.linear() * 100.0).max(1e-9);
    let ends = (near(one.from, other.from) && near(one.to, other.to))
        || (near(one.from, other.to) && near(one.to, other.from));
    ends && curve_direction(&one.curve, &other.curve, tolerance).is_some()
}

/// A dome cell's interior point: the middle of its cut and its rim, in the face's parameters.
///
/// A dome is split into exactly the cells one open cut makes, and each cell is bounded by that cut
/// and one rim arc. The two boundary midpoints are on opposite edges of the cell, so their midpoint
/// in the parameter plane is inside it, and it is on the material's side by construction.
pub(super) fn dome_cell_probe(body: &Body, face: EntityId, tolerance: Tolerance) -> Option<Point3> {
    let face = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|candidate| candidate.id == face)?
        .clone();
    let surface = body.surface(face.surface)?.clone();
    if face.loops.len() == 1 && face.loops[0].coedges.len() == 2 {
        // A trim can pass over a pole. Averaging its longitude with
        // the rim's then selects a different cell on either side of the
        // seam. Interpolate between the spatial arcs and project back.
        let midpoint = |coedge: &Coedge| {
            let edge = body.edge(coedge.edge)?;
            Some(body.curve(edge.curve)?.point_at(0.5))
        };
        let edges = &face.loops[0].coedges;
        let one = midpoint(&edges[0])?;
        let two = midpoint(&edges[1])?;
        let middle = one + (two - one) * 0.5;
        return Some(
            surface
                .closest_point(middle, face.domain, tolerance.linear())?
                .point,
        );
    }
    // Polar-wrapping loops on a sphere or closed-azimuth NURBS dome enclose a pole or equatorial belt
    // whose 2D loop is open in `u`. Check before `sheet_face_probe` so a small chord deviation along
    // `v = const` is not mistaken for a closed 2D loop on the rim itself.
    let linear_tol = (tolerance.linear() * 100.0).max(1e-6);
    let polar_dome = match &surface {
        SurfaceDef::Sphere { .. } => surface_period_u(&surface, tolerance).map(|period| {
            (
                period,
                0.0_f64,
                -std::f64::consts::FRAC_PI_2,
                std::f64::consts::FRAC_PI_2,
                true,
                true,
            )
        }),
        SurfaceDef::Nurbs(nurbs) => {
            let ([u0, u1], [v0, v1]) = nurbs.domain();
            let u_span = (u1 - u0).abs();
            let u_mid = 0.5 * (u0 + u1);
            let closes_u = u_span > 0.0
                && (0..=4).all(|k| {
                    let v = v0 + (v1 - v0) * (k as f64 / 4.0);
                    surface
                        .eval(u0, v)
                        .point
                        .distance(surface.eval(u1, v).point)
                        <= linear_tol
                });
            if closes_u {
                let v0_pole = surface
                    .eval(u0, v0)
                    .point
                    .distance(surface.eval(u_mid, v0).point)
                    <= linear_tol;
                let v1_pole = surface
                    .eval(u0, v1)
                    .point
                    .distance(surface.eval(u_mid, v1).point)
                    <= linear_tol;
                (v0_pole || v1_pole).then_some((u_span, u_mid, v0, v1, v0_pole, v1_pole))
            } else {
                None
            }
        }
        _ => None,
    };
    if let Some((period, u_mid, v_lo, v_hi, lo_pole, hi_pole)) = polar_dome {
        let loop_v_avg = |loop_: &Loop| -> Option<(f64, bool)> {
            let mut v_sum = 0.0;
            let mut count = 0usize;
            let mut u_first: Option<f64> = None;
            let mut u_last: Option<f64> = None;
            for coedge in &loop_.coedges {
                let pc = coedge.pcurve.as_ref()?;
                let p0 = pc.point_at(0.0);
                let p1 = pc.point_at(1.0);
                if u_first.is_none() {
                    u_first = Some(if coedge.sense == Sense::Forward {
                        p0.x
                    } else {
                        p1.x
                    });
                }
                u_last = Some(if coedge.sense == Sense::Forward {
                    p1.x
                } else {
                    p0.x
                });
                for k in 0..=8 {
                    v_sum += pc.point_at(k as f64 / 8.0).y;
                    count += 1;
                }
            }
            let wraps = match (u_first, u_last) {
                (Some(a), Some(b)) => (b - a).abs() > period * 0.5,
                _ => false,
            };
            (count > 0).then(|| (v_sum / count as f64, wraps))
        };
        if face.loops.len() == 1
            && let Some((v_avg, wraps)) = loop_v_avg(&face.loops[0])
            && wraps
        {
            let span = (v_hi - v_lo).abs().max(1e-3);
            let step = span * 1e-4;
            let v_pole = if lo_pole && hi_pole {
                if v_avg >= 0.5 * (v_lo + v_hi) {
                    v_hi - step
                } else {
                    v_lo + step
                }
            } else if hi_pole {
                v_hi - step
            } else {
                v_lo + step
            };
            return Some(surface.eval(u_mid, v_pole).point);
        }
        if face.loops.len() == 2
            && let (Some((v0, w0)), Some((v1, w1))) =
                (loop_v_avg(&face.loops[0]), loop_v_avg(&face.loops[1]))
            && (w0 || w1)
        {
            return Some(surface.eval(u_mid, 0.5 * (v0 + v1)).point);
        }
    }
    sheet_face_probe(body, face.id, tolerance)
}

/// A complete periodic band has no closed polygon in the chart. Probe
/// halfway between the two rims along the same generator, even if tilted.
fn band_probe(body: &Body, face: &Face, surface: &SurfaceDef) -> Option<Point3> {
    let SurfaceDef::Cylinder { axis, .. } = surface else {
        return None;
    };
    let [bottom, top] = face.loops.as_slice() else {
        return None;
    };
    let ray = surface.eval(0., 0.).point;
    let axis = axis.normalized()?;
    let height = |rim: &Loop| {
        let [coedge] = rim.coedges.as_slice() else {
            return None;
        };
        let edge = body.edge(coedge.edge)?;
        match *body.curve(edge.curve)? {
            CurveDef::Circle {
                centre,
                normal,
                span,
                ..
            }
            | CurveDef::Ellipse {
                centre,
                normal,
                span,
                ..
            } if span.abs() == std::f64::consts::TAU
                && normal.dot(axis).abs() > body.tolerance.angular() =>
            {
                Some((centre - ray).dot(normal) / normal.dot(axis))
            }
            _ => None,
        }
    };
    Some(ray + axis * ((height(bottom)? + height(top)?) * 0.5))
}

/// A point inside a cell, read from its own parameter-plane boundary.
///
/// A dome's cells are bounded by open arcs and a rim arc, a loop the generic interior search reads
/// through a periodic chart and can land in the other cell. The loop's pcurves already describe the
/// region exactly in the plane, so an interior point is chosen there and lifted once.
pub(super) fn sheet_face_probe(
    body: &Body,
    face: EntityId,
    tolerance: Tolerance,
) -> Option<Point3> {
    let face = body
        .shells
        .iter()
        .flat_map(|shell| &shell.faces)
        .find(|candidate| candidate.id == face)?
        .clone();
    let surface = body.surface(face.surface)?.clone();
    if let Some(point) = band_probe(body, &face, &surface) {
        return Some(point);
    }
    let period = surface_period_u(&surface, tolerance);
    let mut polygons: Vec<Vec<Point2>> = Vec::new();
    for loop_ in &face.loops {
        let mut points = Vec::new();
        let mut previous: Option<f64> = None;
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge.pcurve.as_ref() else {
                continue;
            };
            const STEPS: usize = 16;
            let sequence: Vec<f64> = if coedge.sense == Sense::Forward {
                (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
            } else {
                (0..=STEPS)
                    .rev()
                    .map(|step| step as f64 / STEPS as f64)
                    .collect()
            };
            for step in sequence {
                let mut point = pcurve.point_at(step);
                if let (Some(period), Some(last)) = (period, previous) {
                    while point.x - last > period * 0.5 {
                        point.x -= period;
                    }
                    while last - point.x > period * 0.5 {
                        point.x += period;
                    }
                }
                previous = Some(point.x);
                if points
                    .last()
                    .is_none_or(|last: &Point2| (last.x - point.x).hypot(last.y - point.y) > 1e-12)
                {
                    points.push(point);
                }
            }
        }
        if points.len() >= 3 {
            polygons.push(points);
        }
    }
    if polygons.is_empty() {
        return None;
    }
    let mut low = Point2::new(f64::INFINITY, f64::INFINITY);
    let mut high = Point2::new(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for polygon in &polygons {
        for point in polygon {
            low.x = low.x.min(point.x);
            low.y = low.y.min(point.y);
            high.x = high.x.max(point.x);
            high.y = high.y.max(point.y);
        }
    }
    let inside = |point: Point2| {
        let mut within = false;
        for polygon in &polygons {
            if crossing(polygon, point) {
                within = !within;
            }
        }
        within
    };
    let clearance = |point: Point2| {
        let mut best = f64::INFINITY;
        for polygon in &polygons {
            for index in 0..polygon.len() {
                let one = polygon[index];
                let two = polygon[(index + 1) % polygon.len()];
                best = best.min(segment_distance(point, one, two));
            }
        }
        best
    };
    const STEPS: usize = 21;
    let mut best: Option<(Point2, f64)> = None;
    for row in 1..STEPS {
        for column in 1..STEPS {
            let point = Point2::new(
                low.x + (high.x - low.x) * column as f64 / STEPS as f64,
                low.y + (high.y - low.y) * row as f64 / STEPS as f64,
            );
            if !inside(point) {
                continue;
            }
            let room = clearance(point);
            if best.is_none_or(|(_, stated)| room > stated) {
                best = Some((point, room));
            }
        }
    }
    let (point, _) = best?;
    Some(surface.eval(point.x, point.y).point)
}

pub(super) fn crossing(polygon: &[Point2], point: Point2) -> bool {
    let mut inside = false;
    let mut previous = polygon[polygon.len() - 1];
    for current in polygon {
        if (current.y > point.y) != (previous.y > point.y) {
            let where_ = (previous.x - current.x) * (point.y - current.y)
                / (previous.y - current.y)
                + current.x;
            if point.x < where_ {
                inside = !inside;
            }
        }
        previous = *current;
    }
    inside
}

pub(super) fn segment_distance(point: Point2, one: Point2, two: Point2) -> f64 {
    let along = Point2::new(two.x - one.x, two.y - one.y);
    let squared = along.x * along.x + along.y * along.y;
    let t = if squared > 0.0 {
        (((point.x - one.x) * along.x + (point.y - one.y) * along.y) / squared).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (point.x - (one.x + along.x * t)).hypot(point.y - (one.y + along.y * t))
}

pub(super) fn survives(
    operation: BooleanOperation,
    side: Side,
    stated: Option<bool>,
    location: PointLocation,
) -> bool {
    if let Some(same_sense) = stated {
        return match operation {
            BooleanOperation::Union | BooleanOperation::Intersection => {
                if same_sense {
                    side == Side::Left
                } else {
                    false
                }
            }
            BooleanOperation::Removal => {
                if same_sense {
                    false
                } else {
                    side == Side::Left
                }
            }
        };
    }
    match (operation, side, location) {
        (BooleanOperation::Union, Side::Left, PointLocation::Outside) => true,
        (BooleanOperation::Union, Side::Right, PointLocation::Outside) => true,
        (BooleanOperation::Intersection, Side::Left, PointLocation::Inside) => true,
        (BooleanOperation::Intersection, Side::Right, PointLocation::Inside) => true,
        (BooleanOperation::Removal, Side::Left, PointLocation::Outside) => true,
        (BooleanOperation::Removal, Side::Right, PointLocation::Inside) => true,
        // A cell on the other boundary with no stated coincidence is inside it for the purpose of
        // what to add: the intersection keeps it, a union leaves the other body's copy to carry the
        // boundary, and a removal keeps the kept body's own cell.
        (BooleanOperation::Intersection, _, PointLocation::OnBoundary { .. }) => true,
        (BooleanOperation::Removal, Side::Left, PointLocation::OnBoundary { .. }) => true,
        _ => false,
    }
}

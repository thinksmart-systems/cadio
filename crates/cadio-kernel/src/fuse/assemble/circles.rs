//! Edge curve matching, coedge chaining, and circular loop collapse during boolean assembly.

use super::super::*;

/// State a loop that is one whole circle as one closed edge.
///
/// Two arcs of one rim are one rim: stating them as two edges lets two faces sample the same circle
/// from different ends, and a mesher pairs samples by position. One closed edge gives both faces the
/// same samples, and a lens rim is then one edge walked once each way, which is the shape ADR 0035
/// asks for.
pub(super) fn collapse_circular_loops(body: &mut Body, tolerance: Tolerance) {
    struct Collapsed {
        edge: EntityId,
        curve: CurveDef,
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
    let mut collapsed: Vec<Collapsed> = body
        .edges
        .iter()
        .filter(|edge| edge.vertices[0] == edge.vertices[1])
        .filter_map(|edge| {
            let curve = body.curve(edge.curve)?;
            match curve {
                CurveDef::Circle { span, .. }
                    if (span.abs() - std::f64::consts::TAU).abs() <= 1e-9 =>
                {
                    Some(Collapsed {
                        edge: edge.id,
                        curve: curve.clone(),
                    })
                }
                _ => None,
            }
        })
        .collect();
    let mut used_senses: Vec<Option<Sense>> = collapsed
        .iter()
        .map(|stated| {
            body.shells
                .iter()
                .flat_map(|shell| &shell.faces)
                .flat_map(|face| &face.loops)
                .flat_map(|loop_| &loop_.coedges)
                .find(|coedge| coedge.edge == stated.edge)
                .map(|coedge| coedge.sense)
        })
        .collect();
    let mut total_uses: std::collections::BTreeMap<EntityId, usize> =
        std::collections::BTreeMap::new();
    let mut circle_uses: std::collections::BTreeMap<EntityId, usize> =
        std::collections::BTreeMap::new();
    let mut candidates: Vec<(usize, usize, usize, CurveDef, PCurve)> = Vec::new();
    for (shell_index, shell) in body.shells.iter().enumerate() {
        for (face_index, face) in shell.faces.iter().enumerate() {
            let surface = body.surfaces.get(face.surface.0);
            for (loop_index, loop_) in face.loops.iter().enumerate() {
                for coedge in &loop_.coedges {
                    *total_uses.entry(coedge.edge).or_default() += 1;
                }
                if loop_.coedges.len() >= 2
                    && let Some((_, circle)) = loop_circle(body, loop_, tolerance)
                    && let Some(surface) = surface
                    && let Some(stated_pcurve) = pcurve::curve_on(surface, &circle)
                        .filter(|pc| pcurve::agrees(surface, &circle, pc, tolerance.linear()))
                        .or_else(|| sampled_pcurve(surface, &circle, tolerance))
                {
                    for coedge in &loop_.coedges {
                        *circle_uses.entry(coedge.edge).or_default() += 1;
                    }
                    candidates.push((shell_index, face_index, loop_index, circle, stated_pcurve));
                }
            }
        }
    }
    let mut replacements: Vec<(usize, usize, usize, Coedge)> = Vec::new();
    for (shell_index, face_index, loop_index, circle, stated_pcurve) in candidates {
        let face = &body.shells[shell_index].faces[face_index];
        let loop_ = &face.loops[loop_index];
        let has_existing = collapsed
            .iter()
            .any(|stated| circle_direction(&stated.curve, &circle, tolerance).is_some());
        let all_edges_collapsible = loop_
            .coedges
            .iter()
            .all(|coedge| total_uses.get(&coedge.edge) == circle_uses.get(&coedge.edge));
        if !has_existing && !all_edges_collapsible {
            continue;
        }
        let Some(surface) = body.surfaces.get(face.surface.0).cloned() else {
            continue;
        };
        let (edge, _canonical, same) = match collapsed
            .iter()
            .find(|stated| circle_direction(&stated.curve, &circle, tolerance).is_some())
        {
            Some(stated) => {
                let same = circle_direction(&stated.curve, &circle, tolerance) == Some(true);
                (stated.edge, stated.curve.clone(), same)
            }
            None => {
                let vertex = builder.id();
                body.vertices.push(Vertex {
                    id: vertex,
                    point: circle.point_at(0.0),
                    tolerance: tolerance
                        .with_linear(tolerance.linear() * 10.0)
                        .unwrap_or(tolerance),
                });
                let index = body.curves.len();
                body.curves.push(circle.clone());
                let edge = builder.id();
                body.edges.push(Edge {
                    id: edge,
                    curve: CurveRef(index),
                    vertices: [vertex, vertex],
                    tolerance,
                });
                collapsed.push(Collapsed {
                    edge,
                    curve: circle.clone(),
                });
                used_senses.push(None);
                (edge, circle.clone(), true)
            }
        };
        let _ = &surface;
        let mut sense = if same {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let slot = collapsed
            .iter()
            .position(|stated| stated.edge == edge)
            .unwrap_or(0);
        match used_senses.get(slot).copied().flatten() {
            Some(stated) if stated == sense => sense = sense.flipped(),
            Some(_) => {}
            None => {
                if let Some(entry) = used_senses.get_mut(slot) {
                    *entry = Some(sense);
                }
            }
        }
        let pcurve = if same {
            stated_pcurve
        } else {
            pcurve_reversed(&stated_pcurve)
        };
        replacements.push((
            shell_index,
            face_index,
            loop_index,
            Coedge {
                pcurve: Some(pcurve),
                edge,
                sense,
            },
        ));
    }
    for (shell, face, loop_index, coedge) in replacements {
        body.shells[shell].faces[face].loops[loop_index].coedges = vec![coedge];
    }
    let used: std::collections::BTreeSet<EntityId> = body
        .shells
        .iter()
        .flat_map(|shell| shell.faces.iter())
        .flat_map(|face| face.loops.iter())
        .flat_map(|loop_| loop_.coedges.iter())
        .map(|coedge| coedge.edge)
        .collect();
    body.edges.retain(|edge| used.contains(&edge.id));
    let vertices: std::collections::BTreeSet<EntityId> =
        body.edges.iter().flat_map(|edge| edge.vertices).collect();
    body.vertices.retain(|vertex| vertices.contains(&vertex.id));
    body.vertices.sort_by_key(|vertex| vertex.id.value());
    body.edges.sort_by_key(|edge| edge.id.value());
}

/// Whether two curves state the same run, whatever parameter each starts at.
///
/// Two faces split the same intersection curve with their own knot insertions, so the same arc can
/// come back as two splines with different parameterizations. The run is the same when the two
/// sampled point sets agree, and its direction follows from where each curve starts.
pub(super) fn edge_curve_match(
    one: &CurveDef,
    other: &CurveDef,
    tolerance: Tolerance,
) -> Option<bool> {
    if let Some(same) = circle_direction(one, other, tolerance) {
        return Some(same);
    }
    let admitted = (tolerance.linear() * 100.0).max(1e-6);
    let samples = |curve: &CurveDef| -> Vec<Point3> {
        (0..=32)
            .map(|step| curve.point_at(step as f64 / 32.0))
            .collect()
    };
    let left = samples(one);
    let right = samples(other);
    let near = |point: Point3, set: &[Point3]| {
        set.iter()
            .any(|candidate| candidate.distance(point) <= admitted)
    };
    if !left.iter().all(|point| near(*point, &right))
        || !right.iter().all(|point| near(*point, &left))
    {
        return None;
    }
    let head = one.point_at(0.0);
    Some(head.distance(other.point_at(0.0)) <= head.distance(other.point_at(1.0)))
}

/// A loop's own parameter-plane statement, sampled in the order the loop walks it.
///
/// Whether two whole circles are one run, whatever parameter each starts at.
pub(super) fn circle_direction(a: &CurveDef, b: &CurveDef, tolerance: Tolerance) -> Option<bool> {
    let (
        CurveDef::Circle {
            centre: one_centre,
            normal: one_normal,
            radius: one_radius,
            ..
        },
        CurveDef::Circle {
            centre: other_centre,
            normal: other_normal,
            radius: other_radius,
            ..
        },
    ) = (a, b)
    else {
        return curve_direction(a, b, tolerance);
    };
    let whole = |curve: &CurveDef| match curve {
        CurveDef::Circle { span, .. } => (span.abs() - std::f64::consts::TAU).abs() <= 1e-9,
        _ => false,
    };
    if !whole(a) || !whole(b) {
        return curve_direction(a, b, tolerance);
    }
    let close = (tolerance.linear() * 100.0).max(1e-9);
    let n1 = one_normal.normalized()?;
    let n2 = other_normal.normalized()?;
    if one_centre.distance(*other_centre) > close
        || (one_radius - other_radius).abs() > close
        || ((n1 - n2).length() > 1e-6 && (n1 + n2).length() > 1e-6)
    {
        return None;
    }
    // The same physical point on both: read where the second reaches the first's start, and compare
    // the direction they leave it.
    let point = a.point_at(0.0);
    let CurveDef::Circle { start, span, .. } = b else {
        return None;
    };
    let angle = CurveDef::angle_of(*other_centre, other_normal.normalized()?, point);
    let mut at = (angle - start) / span;
    at = at.rem_euclid(1.0);
    let step = 1e-3;
    let one = a.point_at(step) - a.point_at(0.0);
    let two = b.point_at((at + step).rem_euclid(1.0)) - b.point_at(at);
    Some(one.dot(two) >= 0.0)
}

/// Order loop coedges head-to-tail when a closed loop stores reversed edges in unreversed order.
pub(in crate::fuse) fn chain_coedges(body: &Body, coedges: &[Coedge]) -> Vec<Coedge> {
    if coedges.len() <= 1 {
        return coedges.to_vec();
    }
    let ends: Option<Vec<(EntityId, EntityId)>> = coedges
        .iter()
        .map(|coedge| {
            let edge = body.edge(coedge.edge)?;
            Some(match coedge.sense {
                Sense::Forward => (edge.vertices[0], edge.vertices[1]),
                Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
            })
        })
        .collect();
    let Some(ends) = ends else {
        return coedges.to_vec();
    };
    if ends
        .iter()
        .enumerate()
        .all(|(i, (_, end))| *end == ends[(i + 1) % ends.len()].0)
    {
        return coedges.to_vec();
    }
    let mut used = vec![false; coedges.len()];
    let mut ordered = Vec::with_capacity(coedges.len());
    used[0] = true;
    ordered.push(coedges[0].clone());
    let mut tail = ends[0].1;
    for _ in 1..coedges.len() {
        let Some(next) = (0..coedges.len()).find(|&idx| !used[idx] && ends[idx].0 == tail) else {
            return coedges.to_vec();
        };
        used[next] = true;
        ordered.push(coedges[next].clone());
        tail = ends[next].1;
    }
    ordered
}

/// A marched section interpolates corrected points at its knots. Prefer a
/// solved point to the interpolant only within this sample's half-step on
/// either side. A knot across a large empty interval belongs to another sector.
fn section_anchor(curve: &CurveDef, t: f64, steps: usize) -> Option<Point3> {
    let CurveDef::Nurbs(spline) = curve else {
        return None;
    };
    let [lo, hi] = spline.domain();
    let u = lo + (hi - lo) * t;
    spline
        .knots
        .iter()
        .copied()
        .min_by(|a, b| (a - u).abs().total_cmp(&(b - u).abs()))
        .filter(|k| (k - u).abs() <= (hi - lo) / (2 * steps) as f64)
        .map(|k| spline.point_at(k))
}

/// The circle a loop is, when its whole boundary is one: the ring it walks and the circle it lies on.
pub(in crate::fuse) fn loop_circle(
    body: &Body,
    loop_: &Loop,
    tolerance: Tolerance,
) -> Option<(Vec<Point3>, CurveDef)> {
    const STEPS: usize = 16;
    let mut points = Vec::new();
    let mut samples = Vec::new();
    let mut start: Option<Point3> = None;
    let mut normal: Option<Vector3> = None;
    let mut centre: Option<Point3> = None;
    let mut radius = 0.0;
    let mut all_circles = true;
    for coedge in chain_coedges(body, &loop_.coedges) {
        let edge = body.edge(coedge.edge)?;
        let curve = body.curve(edge.curve)?;
        match curve {
            CurveDef::Circle {
                centre: at,
                normal: axis,
                radius: arc,
                ..
            } => {
                if all_circles {
                    match (centre, normal) {
                        (Some(known), Some(known_axis)) => {
                            if known.distance(*at) > tolerance.linear() * 100.0
                                || (known_axis.normalized()? - axis.normalized()?).length() > 1e-9
                                || (radius - arc).abs() > tolerance.linear() * 100.0
                            {
                                all_circles = false;
                            }
                        }
                        _ => {
                            centre = Some(*at);
                            normal = Some(axis.normalized()?);
                            radius = *arc;
                        }
                    }
                }
            }
            CurveDef::Nurbs(_) => {
                all_circles = false;
            }
            _ => return None,
        }
        let sequence: Vec<f64> = if coedge.sense == Sense::Forward {
            (0..=STEPS).map(|step| step as f64 / STEPS as f64).collect()
        } else {
            (0..=STEPS)
                .rev()
                .map(|step| step as f64 / STEPS as f64)
                .collect()
        };
        for t in sequence {
            let point = curve.point_at(t);
            if points
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear())
            {
                points.push(point);
                samples.push((curve, t));
            }
        }
        if start.is_none() {
            start = points.first().copied();
        }
    }
    if !all_circles {
        if points.len() < 6 {
            return None;
        }
        let n = points.len();
        // The original samples still check circle membership and winding.
        let anchor = |i: usize| {
            let (curve, t) = samples[i];
            section_anchor(curve, t, STEPS).unwrap_or(points[i])
        };
        let (fit_c, fit_n, fit_r) = circumcircle(points[0], anchor(n / 3), anchor(2 * n / 3))?;
        let unit_n = fit_n.normalized()?;
        let extent = points
            .iter()
            .map(|pt| pt.distance(points[0]))
            .fold(0.0_f64, f64::max);
        if fit_r <= tolerance.linear() || extent <= tolerance.linear() || fit_r > extent * 1e3 {
            return None;
        }
        let admitted = (tolerance.linear() * 100.0).max(fit_r * 1e-6);
        if !points
            .iter()
            .all(|pt| on_circle(*pt, fit_c, unit_n, fit_r, admitted))
        {
            return None;
        }
        centre = Some(fit_c);
        normal = Some(unit_n);
        radius = fit_r;
    }
    let (Some(centre), Some(axis), Some(first)) = (centre, normal, start) else {
        return None;
    };
    if points.len() < 6 {
        return None;
    }
    // The loop is a whole turn when its sampled angles add up to one, whichever way it runs.
    let mut sweep = 0.0;
    let mut previous = CurveDef::angle_of(centre, axis, points[0]);
    for point in &points[1..] {
        let angle = CurveDef::angle_of(centre, axis, *point);
        let mut delta = angle - previous;
        while delta > std::f64::consts::PI {
            delta -= std::f64::consts::TAU;
        }
        while delta < -std::f64::consts::PI {
            delta += std::f64::consts::TAU;
        }
        sweep += delta;
        previous = angle;
    }
    // The first-to-last step closes the ring.
    let mut closing = CurveDef::angle_of(centre, axis, first) - previous;
    while closing > std::f64::consts::PI {
        closing -= std::f64::consts::TAU;
    }
    while closing < -std::f64::consts::PI {
        closing += std::f64::consts::TAU;
    }
    sweep += closing;
    if (sweep.abs() - std::f64::consts::TAU).abs() > 1e-6 {
        return None;
    }
    let canonical = canonical_circle_point(centre, axis, radius)?;
    let start = CurveDef::angle_of(centre, axis, canonical);
    Some((
        points,
        CurveDef::Circle {
            centre,
            normal: axis,
            radius,
            start,
            span: sweep.signum() * std::f64::consts::TAU,
        },
    ))
}

#[test]
fn circle_fitting_uses_only_knots_in_the_sample_sector() {
    let bend = Point3::new(1., 1., 0.);
    let spline = cadio_model::NurbsCurve::new(
        1,
        vec![Point3::new(1., 0., 0.), bend, Point3::new(0., 1., 0.)],
        vec![1.; 3],
        vec![2., 2., 5., 10., 10.],
    )
    .expect("nonuniform knots");
    let arc = CurveDef::Nurbs(spline);
    // Eight samples per eight parameter units. A half-step reaches
    // the knot from either side, but a point in the next bin must stay put.
    assert_eq!(section_anchor(&arc, 2.5 / 8., 8), Some(bend));
    assert_eq!(section_anchor(&arc, 3.5 / 8., 8), Some(bend));
    assert_eq!(section_anchor(&arc, 3.6 / 8., 8), None);
    assert_eq!(section_anchor(&arc, 4. / 8., 8), None);
}

//! Interior trims on a complete periodic band. A loop crossing the seam
//! once separates two bands. A loop of zero winding bounds a disk.
use super::*;
use std::f64::consts::TAU;

struct Section<'a> {
    cut: &'a SplitCurve,
    winding: f64,
    centre: f64,
    half: f64,
    low: f64,
    high: f64,
}

type Partition = (Body, Vec<(EntityId, Option<Point3>)>);

pub(super) fn partition(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    tolerance: Tolerance,
) -> Option<Partition> {
    let surface = body.surface(face.surface)?;
    let SurfaceDef::Cylinder { origin, axis, .. } = surface else {
        return None;
    };
    let axis = axis.normalized()?;
    let domain = face.domain?;
    if (domain.u1 - domain.u0 - TAU).abs() > tolerance.angular()
        || face.loops.iter().any(|r| r.internal)
    {
        return None;
    }
    // Check the actual rims. A domain alone cannot establish full coverage.
    let mut rims = Vec::new();
    for c in face.loops.iter().flat_map(|l| &l.coedges) {
        let edge = body.edge(c.edge)?;
        match body.curve(edge.curve)? {
            CurveDef::Circle {
                centre,
                normal,
                span,
                ..
            } if (span.abs() - TAU).abs() <= tolerance.angular()
                && normal.cross(axis).length() <= tolerance.angular() =>
            {
                rims.push((*centre - *origin).dot(axis))
            }
            CurveDef::Line { direction, .. }
                if direction.cross(axis).length() <= tolerance.angular() => {}
            _ => return None,
        }
    }
    rims.sort_by(f64::total_cmp);
    let [bottom, top] = rims.as_slice() else {
        return None;
    };
    let mut sections = Vec::new();
    for cut in cuts {
        let CurveDef::Nurbs(curve) = &cut.curve_3d else {
            return None;
        };
        let PCurve::Nurbs2(uv) = &cut.pcurve else {
            return None;
        };
        if !cut.closed {
            return None;
        }
        let winding = cut.pcurve.point_at(1.).x - cut.pcurve.point_at(0.).x;
        let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &curve.control {
            let v = (*p - *origin).dot(axis);
            low = low.min(v);
            high = high.max(v);
        }
        if low <= bottom + tolerance.linear() || high >= top - tolerance.linear() {
            return None;
        }
        let (mut left, mut right) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &uv.control {
            left = left.min(p.x);
            right = right.max(p.x);
        }
        sections.push(Section {
            cut,
            winding,
            centre: (left + right) / 2.,
            half: (right - left) / 2.,
            low,
            high,
        });
    }
    sections.sort_by(|a, b| a.low.total_cmp(&b.low));
    let separated = sections
        .windows(2)
        .all(|p| p[1].low - p[0].high > tolerance.linear());
    let bands = separated
        && sections
            .iter()
            .all(|s| (s.winding.abs() - TAU).abs() <= tolerance.angular());
    if !bands {
        for (i, s) in sections.iter().enumerate() {
            if s.winding.abs() > tolerance.angular() || 2. * s.half >= TAU {
                return None;
            }
            for t in &sections[..i] {
                let d = (s.centre - t.centre).rem_euclid(TAU);
                if s.low - t.high <= tolerance.linear()
                    && d.min(TAU - d) <= s.half + t.half + tolerance.angular()
                {
                    return None;
                }
            }
        }
    }
    let mut sheet = SheetParts::new(surface.clone(), None, face.sense, face.tolerance, tolerance);
    let mut ring = |curve: CurveDef, pc: PCurve| {
        let vertex = sheet.vertex(curve.point_at(0.));
        let edge = sheet.edge(curve, [vertex, vertex]);
        sheet.pcurves.insert(edge, pc);
        edge
    };
    let mut level = |v| {
        let curve = level_circle(surface, v)?;
        let pc = sampled_pcurve(surface, &curve, tolerance)?;
        Some(ring(curve, pc))
    };
    let mut start = (level(*bottom)?, Sense::Forward);
    let end = (level(*top)?, Sense::Reversed);
    let edges: Vec<_> = sections
        .iter()
        .map(|s| ring(s.cut.curve_3d.clone(), s.cut.pcurve.clone()))
        .collect();
    let mut work = Vec::new();
    let mut holes = Vec::new();
    let mut from = *bottom;
    let mut until = *top;
    let probe = |a, b| Some(surface.eval(domain.u0, 0.5 * (a + b)).point);
    for (s, edge) in sections.iter().zip(edges) {
        let direction = if bands {
            s.winding
        } else {
            pcurve_area(&s.cut.pcurve)
        };
        let sense = if direction > 0. {
            Sense::Forward
        } else {
            Sense::Reversed
        };
        let opposite = (vec![(edge, sense.flipped())], !bands);
        if bands {
            let id = sheet.face(vec![(vec![start], false), opposite]);
            work.push((id, probe(from, s.low)));
            start = (edge, sense);
            from = s.high;
        } else {
            let id = sheet.face(vec![(vec![(edge, sense)], false)]);
            work.push((id, None));
            holes.push(opposite);
            until = until.min(s.low);
        }
    }
    let mut outer = vec![(vec![start], false), (vec![end], false)];
    outer.extend(holes);
    work.push((sheet.face(outer), probe(from, until)));
    Some((sheet.finish(), work))
}

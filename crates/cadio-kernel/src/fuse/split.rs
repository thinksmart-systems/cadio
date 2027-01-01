use super::*;
mod periodic;

// ---------------------------------------------------------------------------------------------
// Imprinting
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone)]
pub(super) struct WorkFace {
    pub(super) origin: usize,
    pub(super) sheet: Option<usize>,
    pub(super) face: EntityId,
    pub(super) probe: Option<Point3>,
}

pub(super) fn split_side(
    _side: Side,
    body: &Body,
    faces: &[EntityId],
    cuts: &[Vec<SplitCurve>],
    sheets: &mut Vec<Body>,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Vec<WorkFace>, KernelError> {
    let mut work = Vec::new();
    for (index, face) in faces.iter().enumerate() {
        let id = *face;
        let Some(stated) = body
            .shells
            .iter()
            .flat_map(|shell| &shell.faces)
            .find(|face| face.id == id)
        else {
            continue;
        };
        if cuts[index].is_empty() {
            work.push(WorkFace {
                origin: index,
                sheet: None,
                face: id,
                probe: None,
            });
            continue;
        }
        let dome = is_dome(body, stated);
        let sphere_dome_axis = if dome
            && matches!(
                body.surface(stated.surface),
                Some(SurfaceDef::Sphere { .. })
            ) {
            loop_circle(body, &stated.loops[0], tolerance).and_then(|(_, curve)| match curve {
                CurveDef::Circle {
                    centre,
                    normal,
                    span,
                    ..
                } => normal.normalized().map(|axis| {
                    let sign = if stated.sense == Sense::Forward {
                        1.0
                    } else {
                        -1.0
                    };
                    (centre, axis * span.signum() * sign)
                }),
                _ => None,
            })
        } else {
            None
        };
        let step = rim_extent(body, stated).map_or(tolerance.linear(), |extent| extent * 1e-3);
        let mut exact: Vec<SplitCurve> = cuts[index]
            .iter()
            .filter(|cut| {
                if let Some((centre, dome_axis)) = sphere_dome_axis {
                    (0..=8).any(|k| {
                        let pt = cut.curve_3d.point_at(k as f64 / 8.0);
                        (Vector3::from(pt) - Vector3::from(centre)).dot(dome_axis)
                            > tolerance.linear()
                    })
                } else {
                    cut_through_face(body, stated, &cut.pcurve, step, tolerance)
                }
            })
            .map(|cut| exact_cut(body, stated, cut, tolerance).unwrap_or_else(|| cut.clone()))
            .collect();
        if exact.is_empty() {
            work.push(WorkFace {
                origin: index,
                sheet: None,
                face: id,
                probe: None,
            });
            continue;
        }
        exact.dedup_by(|one, other| {
            curve_direction(&one.curve_3d, &other.curve_3d, tolerance).is_some()
        });
        if let Some((sheet, cells)) = periodic::partition(body, stated, &exact, tolerance) {
            let slot = sheets.len();
            for (face, probe) in cells {
                work.push(WorkFace {
                    origin: index,
                    sheet: Some(slot),
                    face,
                    probe: probe.or_else(|| sheet_face_probe(&sheet, face, tolerance)),
                });
            }
            sheets.push(sheet);
            continue;
        }
        let band = if matches!(
            body.surface(stated.surface),
            Some(SurfaceDef::Cylinder { .. } | SurfaceDef::Cone { .. })
        ) {
            split_band_levels(body, stated, &exact, tolerance)?
        } else {
            None
        };
        let (sheet, subfaces) = if let Some((sheet, faces)) = band {
            (sheet, faces)
        } else if dome {
            match split_dome(body, stated, &exact, operation, tolerance)? {
                Some((sheet, faces)) => (sheet, faces),
                None => {
                    // Every cut the face received lies on its own rim: it splits nothing.
                    work.push(WorkFace {
                        origin: index,
                        sheet: None,
                        face: id,
                        probe: None,
                    });
                    continue;
                }
            }
        } else {
            // A vertex allowance elsewhere in the stock says nothing
            // about the separation of these imprints.
            match split_face(body, id, &exact, tolerance) {
                Ok(split) => (split.sheet, split.face_ids),
                Err(crate::face_split::FaceSplitError::NoOpSplit) => {
                    // The cuts lie on the face's own boundary or outside it: nothing was divided,
                    // and the face passes through whole.
                    work.push(WorkFace {
                        origin: index,
                        sheet: None,
                        face: id,
                        probe: None,
                    });
                    continue;
                }
                Err(error) => {
                    return Err(KernelError::unsupported(
                        Capability::Boolean(operation),
                        format!("face {} could not be imprinted: {error}", id.value()),
                    ));
                }
            }
        };
        let mut sheet = sheet;
        rewrite_band_sheet(&mut sheet, tolerance);
        if matches!(
            body.surface(stated.surface),
            Some(SurfaceDef::Torus { .. } | SurfaceDef::Revolution { .. })
        ) {
            let ids: Vec<EntityId> = subfaces.clone();
            for id in ids {
                let found = sheet
                    .shells
                    .iter()
                    .flat_map(|shell| &shell.faces)
                    .find(|face| face.id == id && face.domain.is_none())
                    .cloned();
                let Some(found) = found else {
                    continue;
                };
                let Some(box_) = stated_box(&sheet, &found, tolerance) else {
                    continue;
                };
                if let Some(stored) = sheet
                    .shells
                    .iter_mut()
                    .flat_map(|shell| &mut shell.faces)
                    .find(|face| face.id == id)
                {
                    stored.domain = Some(box_);
                }
            }
        }
        let slot = sheets.len();
        sheets.push(sheet);
        for subface in subfaces {
            let probe = if dome {
                dome_cell_probe(&sheets[slot], subface, tolerance)
            } else {
                sheet_face_probe(&sheets[slot], subface, tolerance)
            };
            work.push(WorkFace {
                origin: index,
                sheet: Some(slot),
                face: subface,
                probe,
            });
        }
    }
    Ok(work)
}

/// Whether a face's whole boundary is one closing circular rim on a dome whose chart has no stated height.
pub(super) fn is_dome(body: &Body, face: &Face) -> bool {
    if matches!(body.surface(face.surface), Some(SurfaceDef::Plane { .. }))
        || face.loops.len() != 1
        || face.loops[0].internal
    {
        return false;
    }
    let coedges = &face.loops[0].coedges;
    if coedges.len() == 1 {
        let coedge = &coedges[0];
        return body
            .edge(coedge.edge)
            .is_some_and(|edge| edge.vertices[0] == edge.vertices[1]);
    }
    !coedges.is_empty()
        && matches!(body.surface(face.surface), Some(SurfaceDef::Sphere { .. }))
        && loop_circle(body, &face.loops[0], body.tolerance).is_some()
}

/// Split a dome across the cuts that reach it: a cell per side of an open cut, or a cap and its
/// remaining annulus for a closed one.
///
/// The chart of a dome has one rim and a degenerate pole, so there is no rectangle to imprint in.
/// The cells are stated from the curves that already exist — the cut and the rim arcs between its
/// ends — with the rim walked the way the face walks it, which keeps both cells on the material's
/// side of the parameter plane.
pub(super) fn split_dome(
    body: &Body,
    face: &Face,
    cuts: &[SplitCurve],
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<Option<(Body, Vec<EntityId>)>, KernelError> {
    let refuse = |reason: &str| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            format!(
                "the dome face {} could not be split: {reason}",
                face.id.value()
            ),
        )
    };
    let single_rim = if face.loops[0].coedges.len() == 1 {
        let coedge = &face.loops[0].coedges[0];
        let Some(rim_edge) = body.edge(coedge.edge) else {
            return Ok(None);
        };
        let Some(rim_curve) = body.curve(rim_edge.curve).cloned() else {
            return Ok(None);
        };
        let CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } = rim_curve
        else {
            return Ok(None);
        };
        Some((centre, normal, radius, start, span, coedge.sense))
    } else {
        None
    };
    let (centre, normal, radius) = if let Some((centre, normal, radius, ..)) = single_rim {
        (centre, normal, radius)
    } else {
        let Some((
            _,
            CurveDef::Circle {
                centre,
                normal,
                radius,
                ..
            },
        )) = loop_circle(body, &face.loops[0], tolerance)
        else {
            return Ok(None);
        };
        (centre, normal, radius)
    };
    let surface = body
        .surfaces
        .get(face.surface.0)
        .cloned()
        .ok_or_else(|| refuse("it names no surface"))?;
    let admitted = tolerance.linear() * 100.0;
    // A cut that lies on the rim is the rim: it divides nothing.
    let live: Vec<&SplitCurve> = cuts
        .iter()
        .filter(|cut| {
            !(0..=8).all(|step| {
                let point = cut.curve_3d.point_at(step as f64 / 8.0);
                on_circle(point, centre, normal, radius, admitted)
            })
        })
        .collect();
    if live.is_empty() {
        return Ok(None);
    }
    let joined;
    let cut: &SplitCurve = if live.len() > 1 {
        match join_dome_cuts(&live, &surface, tolerance) {
            Some(stated) => {
                joined = stated;
                &joined
            }
            None => {
                return Err(refuse(
                    "more than one cut reaches a dome, and they are not one arc",
                ));
            }
        }
    } else {
        live[0]
    };
    let p1 = cut.curve_3d.point_at(0.0);
    let p2 = cut.curve_3d.point_at(1.0);
    let closed_cut = cut.closed
        || (p1.distance(p2) <= admitted && !on_circle(p1, centre, normal, radius, admitted));
    if closed_cut {
        return Ok(Some(closed_dome(
            body, &surface, face, cut, operation, tolerance,
        )?));
    }
    if !on_circle(p1, centre, normal, radius, admitted)
        || !on_circle(p2, centre, normal, radius, admitted)
    {
        return Err(refuse(
            "an open cut ends off the rim, which is not a dome split",
        ));
    }
    let Some((centre, normal, radius, start, span, rim_sense)) = single_rim else {
        return split_multi_arc_open_dome(
            body, &surface, face, cut, admitted, operation, tolerance,
        )
        .map(Some);
    };
    // The direction the face walks its rim, so both cells keep the material on the same side.
    let (d_start, d_span) = if rim_sense == Sense::Forward {
        (start, span)
    } else {
        (start + span, -span)
    };
    let parameter = |point: Point3| {
        let angle = CurveDef::angle_of(centre, normal, point);
        ((angle - d_start) / d_span).rem_euclid(1.0)
    };
    let (t1, t2) = (parameter(p1), parameter(p2));
    let delta = (t1 - t2).rem_euclid(1.0);
    if delta <= 1e-9 || delta >= 1.0 - 1e-9 {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    // Split the shared 3D rim first. A coedge may have no pcurve or
    // use a nonlinear chart. Assembly derives each new arc's own trim.
    let mut sheet = SheetParts::new(surface, None, face.sense, face.tolerance, tolerance);
    let v1 = sheet.vertex(p1);
    let v2 = sheet.vertex(p2);
    let cut_edge = sheet.edge(cut.curve_3d.clone(), [v1, v2]);
    sheet.pcurves.insert(cut_edge, cut.pcurve.clone());
    let edge_a = sheet.edge(
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start + d_span * t2,
            span: d_span * delta,
        },
        [v2, v1],
    );
    let edge_b = sheet.edge(
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start + d_span * t1,
            span: d_span * (1.0 - delta),
        },
        [v1, v2],
    );
    let first = sheet.face(vec![(
        vec![(edge_a, Sense::Forward), (cut_edge, Sense::Forward)],
        false,
    )]);
    let second = sheet.face(vec![(
        vec![(edge_b, Sense::Forward), (cut_edge, Sense::Reversed)],
        false,
    )]);
    Ok(Some((sheet.finish(), vec![first, second])))
}

/// The pieces of a dome's own rim stated as the one arc they are.
///
/// A march can stop and start again along the same circle, leaving several pieces of one cut. On a
/// dome only one arc reaches it, so the pieces are chained by their shared ends and re-stated as
/// the single circle arc between the two ends that occur once.
pub(super) fn join_dome_cuts(
    cuts: &[&SplitCurve],
    surface: &SurfaceDef,
    tolerance: Tolerance,
) -> Option<SplitCurve> {
    let mut samples: Vec<Point3> = Vec::new();
    for cut in cuts {
        for step in 0..=8 {
            let point = cut.curve_3d.point_at(step as f64 / 8.0);
            if samples
                .last()
                .is_none_or(|last: &Point3| last.distance(point) > tolerance.linear())
            {
                samples.push(point);
            }
        }
    }
    if samples.len() < 6 {
        return None;
    }
    let count = samples.len();
    let mut circle = None;
    for offset in 0..3 {
        let one = samples[offset % count];
        let two = samples[(count / 3 + offset) % count];
        let three = samples[(2 * count / 3 + offset) % count];
        if let Some(found) = circumcircle(one, two, three) {
            let (centre, normal, radius) = found;
            let admitted = (tolerance.linear() * 100.0).max(radius * 1e-6);
            if samples
                .iter()
                .all(|point| on_circle(*point, centre, normal, radius, admitted))
            {
                circle = Some((centre, normal, radius));
                break;
            }
        }
    }
    let (centre, normal, radius) = circle?;
    // The arc is the samples' own span: the one gap between neighbours that they do not occupy.
    let mut angles: Vec<f64> = samples
        .iter()
        .map(|point| CurveDef::angle_of(centre, normal, *point))
        .collect();
    angles.sort_by(|one, other| one.total_cmp(other));
    let mut gap = (0.0, 0.0);
    for index in 0..angles.len() {
        let next = (index + 1) % angles.len();
        let mut width = angles[next] - angles[index];
        if next == 0 {
            width += std::f64::consts::TAU;
        }
        if width > gap.0 {
            gap = (width, angles[next]);
        }
    }
    let endpoint_snap = (tolerance.linear() * 100.0).max(radius * 1e-4);
    let endpoints: Vec<Point3> = cuts
        .iter()
        .flat_map(|cut| [cut.curve_3d.point_at(0.0), cut.curve_3d.point_at(1.0)])
        .collect();
    let all_endpoints_paired = !endpoints.is_empty()
        && endpoints.iter().enumerate().all(|(i, p)| {
            endpoints
                .iter()
                .enumerate()
                .any(|(j, q)| j != i && p.distance(*q) <= endpoint_snap)
        });
    if all_endpoints_paired && gap.0 < 0.5 {
        let curve = CurveDef::Circle {
            centre,
            normal,
            radius,
            start: gap.1,
            span: std::f64::consts::TAU,
        };
        let pcurve = sampled_pcurve(surface, &curve, tolerance)?;
        return Some(SplitCurve::new(curve, pcurve, true));
    }
    let span = std::f64::consts::TAU - gap.0;
    if span <= 1e-9 {
        return None;
    }
    let curve = CurveDef::Circle {
        centre,
        normal,
        radius,
        start: gap.1,
        span,
    };
    let pcurve = sampled_pcurve(surface, &curve, tolerance)?;
    Some(SplitCurve::new(curve, pcurve, false))
}

/// The winding of a trim about a collapsed boundary distinguishes a
/// polar cap from a small interior loop with zero net turn.
fn polar_cut_reversed(
    patch: &cadio_model::NurbsSurface,
    cut: &PCurve,
    sense: Sense,
) -> Option<bool> {
    let (along_u, side) = crate::nurbs::polar_axis(patch)?;
    let (us, vs) = patch.domain();
    let angles = if along_u { us } else { vs };
    let period = angles[1] - angles[0];
    let angle = |t| {
        let uv = cut.point_at(t);
        if along_u { uv.x } else { uv.y }
    };
    let mut turn = 0.;
    let mut previous = angle(0.);
    for i in 1..=16 {
        let next = angle(f64::from(i) / 16.);
        let step = (next - previous) / period;
        turn += step - step.round();
        previous = next;
    }
    if turn.abs() < 0.5 {
        return None;
    }
    let positive = (side == 1) == along_u;
    Some((turn * sense.sign() > 0.) != positive)
}

/// A dome cut by one closed curve: the cap inside it and the annulus around it.
pub(super) fn closed_dome(
    body: &Body,
    surface: &SurfaceDef,
    face: &Face,
    cut: &SplitCurve,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(Body, Vec<EntityId>), KernelError> {
    let mut curve = cut.curve_3d.clone();
    let mut pcurve = cut.pcurve.clone();
    // A closed latitude wraps around the chart. Its signed UV area depends
    // on the seam, while the oriented circle points at the enclosed pole.
    let reverse = match (surface, &curve) {
        (
            SurfaceDef::Sphere { centre, .. },
            CurveDef::Circle {
                centre: origin,
                normal,
                span,
                ..
            },
        ) => (*origin - *centre).dot(*normal) * span * face.sense.sign() < 0.,
        (SurfaceDef::Nurbs(patch), _) => polar_cut_reversed(patch, &pcurve, face.sense)
            .unwrap_or_else(|| pcurve_area(&pcurve) < 0.),
        _ => pcurve_area(&pcurve) < 0.,
    };
    if reverse && let Some(flipped) = curve_reversed(&curve) {
        curve = flipped;
        pcurve = pcurve_reversed(&pcurve);
    }
    let domain = if matches!(surface, SurfaceDef::Sphere { .. }) {
        None
    } else {
        face.domain
    };
    let mut sheet = SheetParts::new(
        surface.clone(),
        domain,
        face.sense,
        face.tolerance,
        tolerance,
    );
    let mut outer_coedges = Vec::with_capacity(face.loops[0].coedges.len());
    for coedge in chain_coedges(body, &face.loops[0].coedges) {
        let Some(rim_edge) = body.edge(coedge.edge) else {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                format!("the dome face {} rim edge is missing", face.id.value()),
            ));
        };
        let Some(rim_curve) = body.curve(rim_edge.curve).cloned() else {
            return Err(KernelError::unsupported(
                Capability::Boolean(operation),
                format!("the dome face {} rim curve is missing", face.id.value()),
            ));
        };
        let v0 = body
            .vertex(rim_edge.vertices[0])
            .map(|vertex| vertex.point)
            .unwrap_or_else(|| rim_curve.point_at(0.0));
        let v1 = body
            .vertex(rim_edge.vertices[1])
            .map(|vertex| vertex.point)
            .unwrap_or_else(|| rim_curve.point_at(1.0));
        let start_vertex = sheet.vertex(v0);
        let end_vertex = if rim_edge.vertices[0] == rim_edge.vertices[1] {
            start_vertex
        } else {
            sheet.vertex(v1)
        };
        let rim_pcurve = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            .or_else(|| sampled_pcurve(surface, &rim_curve, tolerance));
        let edge_id = sheet.edge(rim_curve, [start_vertex, end_vertex]);
        if let Some(rim_pcurve) = rim_pcurve {
            sheet.pcurves.insert(edge_id, rim_pcurve);
        }
        outer_coedges.push((edge_id, coedge.sense));
    }
    let start = curve.point_at(0.0);
    let vertex = sheet.vertex(start);
    let cut_edge = sheet.edge(curve, [vertex, vertex]);
    sheet.pcurves.insert(cut_edge, pcurve);
    let cap = sheet.face(vec![(vec![(cut_edge, Sense::Forward)], false)]);
    let annulus = sheet.face(vec![
        (outer_coedges, false),
        (vec![(cut_edge, Sense::Reversed)], true),
    ]);
    Ok((sheet.finish(), vec![cap, annulus]))
}

/// Split a dome whose outer rim is formed by multiple circular arcs across one open cut.
pub(super) fn split_multi_arc_open_dome(
    body: &Body,
    surface: &SurfaceDef,
    face: &Face,
    cut: &SplitCurve,
    admitted: f64,
    operation: BooleanOperation,
    tolerance: Tolerance,
) -> Result<(Body, Vec<EntityId>), KernelError> {
    let refuse = |reason: &str| {
        KernelError::unsupported(
            Capability::Boolean(operation),
            format!(
                "the dome face {} could not be split: {reason}",
                face.id.value()
            ),
        )
    };
    struct ArcPiece {
        centre: Point3,
        normal: Vector3,
        radius: f64,
        d_start: f64,
        d_span: f64,
        start: Point3,
        end: Point3,
        pcurve: Option<PCurve>,
    }
    let mut pieces: Vec<ArcPiece> = Vec::with_capacity(face.loops[0].coedges.len());
    for coedge in chain_coedges(body, &face.loops[0].coedges) {
        let rim_edge = body
            .edge(coedge.edge)
            .ok_or_else(|| refuse("rim edge missing"))?;
        let Some(CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        }) = body.curve(rim_edge.curve).cloned()
        else {
            return Err(refuse("non-circular arc on dome rim"));
        };
        let (d_start, d_span) = if coedge.sense == Sense::Forward {
            (start, span)
        } else {
            (start + span, -span)
        };
        let directed = CurveDef::Circle {
            centre,
            normal,
            radius,
            start: d_start,
            span: d_span,
        };
        let dir_pcurve = coedge
            .pcurve
            .clone()
            .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            .map(|pc| {
                if coedge.sense == Sense::Forward {
                    pc
                } else {
                    pcurve_reversed(&pc)
                }
            });
        pieces.push(ArcPiece {
            centre,
            normal,
            radius,
            d_start,
            d_span,
            start: directed.point_at(0.0),
            end: directed.point_at(1.0),
            pcurve: dir_pcurve,
        });
    }
    let split_at = |pieces: &mut Vec<ArcPiece>, target: Point3| -> Option<usize> {
        for (idx, piece) in pieces.iter().enumerate() {
            if piece.start.distance(target) <= admitted {
                return Some(idx);
            }
        }
        for idx in 0..pieces.len() {
            let piece = &pieces[idx];
            let angle = CurveDef::angle_of(piece.centre, piece.normal, target);
            let s = ((angle - piece.d_start) / piece.d_span)
                .rem_euclid(std::f64::consts::TAU / piece.d_span.abs());
            if s > 1e-6 && s < 1.0 - 1e-6 {
                let c = CurveDef::Circle {
                    centre: piece.centre,
                    normal: piece.normal,
                    radius: piece.radius,
                    start: piece.d_start,
                    span: piece.d_span,
                };
                if c.point_at(s).distance(target) <= admitted {
                    let (pc1, pc2) = match &piece.pcurve {
                        Some(pc) => rim_arc(pc, 0.0, s, s, 1.0 - s)
                            .map(|(a, b)| (Some(a), Some(b)))
                            .unwrap_or((None, None)),
                        None => (None, None),
                    };
                    let mid = target;
                    let first = ArcPiece {
                        centre: piece.centre,
                        normal: piece.normal,
                        radius: piece.radius,
                        d_start: piece.d_start,
                        d_span: piece.d_span * s,
                        start: piece.start,
                        end: mid,
                        pcurve: pc1,
                    };
                    let second = ArcPiece {
                        centre: piece.centre,
                        normal: piece.normal,
                        radius: piece.radius,
                        d_start: piece.d_start + piece.d_span * s,
                        d_span: piece.d_span * (1.0 - s),
                        start: mid,
                        end: piece.end,
                        pcurve: pc2,
                    };
                    pieces.splice(idx..=idx, [first, second]);
                    return Some(idx + 1);
                }
            }
        }
        None
    };
    let p1 = cut.curve_3d.point_at(0.0);
    let p2 = cut.curve_3d.point_at(1.0);
    if p1.distance(p2) <= admitted {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    split_at(&mut pieces, p1).ok_or_else(|| refuse("cut start misses dome rim"))?;
    let idx2 = split_at(&mut pieces, p2).ok_or_else(|| refuse("cut end misses dome rim"))?;
    let idx1 = pieces
        .iter()
        .position(|piece| piece.start.distance(p1) <= admitted)
        .ok_or_else(|| refuse("cut start index lost"))?;
    if idx1 == idx2 {
        return Err(refuse("the cut's two ends are one point of the rim"));
    }
    let domain = if matches!(surface, SurfaceDef::Sphere { .. }) {
        None
    } else {
        face.domain
    };
    let mut sheet = SheetParts::new(
        surface.clone(),
        domain,
        face.sense,
        face.tolerance,
        tolerance,
    );
    let v1 = sheet.vertex(p1);
    let v2 = sheet.vertex(p2);
    let cut_edge = sheet.edge(cut.curve_3d.clone(), [v1, v2]);
    sheet.pcurves.insert(cut_edge, cut.pcurve.clone());
    let mut edge_ids = Vec::with_capacity(pieces.len());
    for (idx, piece) in pieces.iter().enumerate() {
        let next_idx = (idx + 1) % pieces.len();
        let sv = if idx == idx1 {
            v1
        } else if idx == idx2 {
            v2
        } else {
            sheet.vertex(piece.start)
        };
        let ev = if next_idx == idx1 {
            v1
        } else if next_idx == idx2 {
            v2
        } else {
            sheet.vertex(piece.end)
        };
        let curve = CurveDef::Circle {
            centre: piece.centre,
            normal: piece.normal,
            radius: piece.radius,
            start: piece.d_start,
            span: piece.d_span,
        };
        let eid = sheet.edge(curve, [sv, ev]);
        if let Some(pc) = &piece.pcurve {
            sheet.pcurves.insert(eid, pc.clone());
        }
        edge_ids.push(eid);
    }
    let n = edge_ids.len();
    let mut loop_a = Vec::new();
    let mut cur = idx2;
    while cur != idx1 {
        loop_a.push((edge_ids[cur], Sense::Forward));
        cur = (cur + 1) % n;
    }
    loop_a.push((cut_edge, Sense::Forward));
    let mut loop_b = Vec::new();
    let mut cur = idx1;
    while cur != idx2 {
        loop_b.push((edge_ids[cur], Sense::Forward));
        cur = (cur + 1) % n;
    }
    loop_b.push((cut_edge, Sense::Reversed));
    let first = sheet.face(vec![(loop_a, false)]);
    let second = sheet.face(vec![(loop_b, false)]);
    Ok((sheet.finish(), vec![first, second]))
}

/// The line chart of the two rim arcs an open cut leaves between its ends.
pub(super) fn rim_arc(
    pcurve: &PCurve,
    t2: f64,
    t1: f64,
    _t1_end: f64,
    _second: f64,
) -> Option<(PCurve, PCurve)> {
    let straight = match pcurve {
        PCurve::Line2 { .. } => true,
        PCurve::Nurbs2(spline) => spline.degree == 1,
        _ => false,
    };
    if !straight {
        return None;
    }
    let slope = pcurve.point_at(1.0).x - pcurve.point_at(0.0).x;
    let lift = |t: f64, from: f64| {
        let mut point = pcurve.point_at(t);
        if t < from {
            point.x += slope.signum() * slope.abs();
        }
        point
    };
    let a_from = pcurve.point_at(t2);
    let a_to = lift(t1, t2);
    let b_from = pcurve.point_at(t1);
    let b_to = lift(t2, t1);
    Some((
        PCurve::Line2 {
            from: a_from,
            to: a_to,
        },
        PCurve::Line2 {
            from: b_from,
            to: b_to,
        },
    ))
}

pub(super) fn pcurve_area(pcurve: &PCurve) -> f64 {
    let mut area = 0.0;
    let mut previous = pcurve.point_at(0.0);
    for step in 1..=32 {
        let point = pcurve.point_at(step as f64 / 32.0);
        area += previous.x * point.y - point.x * previous.y;
        previous = point;
    }
    area * 0.5
}

pub(super) fn on_circle(
    point: Point3,
    centre: Point3,
    normal: Vector3,
    radius: f64,
    admitted: f64,
) -> bool {
    let offset = Vector3::from(point) - Vector3::from(centre);
    let axis = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let radial = (offset - axis * offset.dot(axis)).length();
    (radial - radius).abs() + offset.dot(axis).abs() <= admitted
}

pub(super) fn curve_reversed(curve: &CurveDef) -> Option<CurveDef> {
    match curve {
        CurveDef::Line { .. } => Some(CurveDef::line(curve.point_at(1.0), curve.point_at(0.0))),
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => Some(CurveDef::Circle {
            centre: *centre,
            normal: *normal,
            radius: *radius,
            start: start + span,
            span: -span,
        }),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => Some(CurveDef::Ellipse {
            centre: *centre,
            normal: *normal,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        }),
        CurveDef::Nurbs(spline) => {
            let total = spline.knots.first().copied().unwrap_or(0.0)
                + spline.knots.last().copied().unwrap_or(1.0);
            Some(CurveDef::Nurbs(cadio_model::NurbsCurve {
                degree: spline.degree,
                control: spline.control.iter().rev().copied().collect(),
                weights: spline.weights.iter().rev().copied().collect(),
                knots: spline.knots.iter().rev().map(|knot| total - knot).collect(),
            }))
        }
        CurveDef::CylinderSeam {
            first_origin,
            first_axis,
            second_origin,
            second_axis,
            radius,
            branch,
            start,
            span,
        } => Some(CurveDef::CylinderSeam {
            first_origin: *first_origin,
            first_axis: *first_axis,
            second_origin: *second_origin,
            second_axis: *second_axis,
            radius: *radius,
            branch: *branch,
            start: start + span,
            span: -span,
        }),
    }
}

/// The pieces of a split face, stated before the body is closed.
pub(super) struct SheetParts {
    pub(super) builder: Builder,
    pub(super) surface: SurfaceDef,
    pub(super) sense: Sense,
    pub(super) domain: Option<Domain>,
    pub(super) vertices: Vec<Vertex>,
    pub(super) curves: Vec<CurveDef>,
    pub(super) edges: Vec<Edge>,
    pub(super) pcurves: BTreeMap<EntityId, PCurve>,
    pub(super) faces_out: Vec<Face>,
    pub(super) face_tolerance: Tolerance,
    pub(super) tolerance: Tolerance,
}

impl SheetParts {
    fn new(
        surface: SurfaceDef,
        domain: Option<Domain>,
        sense: Sense,
        face_tolerance: Tolerance,
        tolerance: Tolerance,
    ) -> Self {
        Self {
            builder: Builder::new(),
            surface,
            domain,
            sense,
            vertices: Vec::new(),
            curves: Vec::new(),
            edges: Vec::new(),
            pcurves: BTreeMap::new(),
            faces_out: Vec::new(),
            face_tolerance,
            tolerance,
        }
    }

    fn vertex(&mut self, point: Point3) -> EntityId {
        if let Some(found) = self.vertices.iter().find(|vertex| vertex.point == point) {
            return found.id;
        }
        let id = self.builder.id();
        self.vertices.push(Vertex {
            id,
            point,
            tolerance: self.tolerance,
        });
        id
    }

    fn edge(&mut self, curve: CurveDef, vertices: [EntityId; 2]) -> EntityId {
        self.curves.push(curve);
        let index = self.curves.len() - 1;
        let id = self.builder.id();
        self.edges.push(Edge {
            id,
            curve: CurveRef(index),
            vertices,
            tolerance: self.tolerance,
        });
        id
    }

    fn face(&mut self, loops: Vec<(Vec<(EntityId, Sense)>, bool)>) -> EntityId {
        let id = self.builder.id();
        let loops = loops
            .into_iter()
            .map(|(coedges, internal)| Loop {
                internal,
                split: None,
                coedges: coedges
                    .into_iter()
                    .map(|(edge, sense)| Coedge {
                        pcurve: self.pcurves.get(&edge).cloned(),
                        edge,
                        sense,
                    })
                    .collect(),
            })
            .collect();
        self.faces_out.push(Face {
            id,
            surface: SurfaceRef(0),
            sense: self.sense,
            loops,
            domain: self.domain,
            tolerance: self.face_tolerance,
        });
        id
    }

    fn finish(mut self) -> Body {
        let mut vertices = self.vertices;
        let mut edges = self.edges;
        vertices.sort_by_key(|vertex| vertex.id.value());
        edges.sort_by_key(|edge| edge.id.value());
        let mut body = Body {
            kind: BodyKind::Sheet,
            id: self.builder.id(),
            tolerance: self.tolerance,
            sweep: None,
            shells: vec![Shell {
                boundary: None,
                faces: self.faces_out,
            }],
            edges,
            vertices,
            surfaces: vec![self.surface],
            curves: self.curves,
        };
        crate::pcurve::fill_pcurves(&mut body);
        body
    }
}

/// Whether two coincident patches share area, rather than meeting along a boundary.
///
/// The surface classifier states one surface and the pair's box states that they touch; only the
/// trims can say whether one face's inside is the other's. Two readings say yes: a point well
/// inside one face that the other carries, and a rim of either face that runs through the other.
/// The second is what a **partial** overlap states — two blocks slid along one axis share four
/// walls over part of their area, and neither face's middle is inside the other.
pub(super) fn patches_really_overlap(
    first: &Body,
    one: &Face,
    second: &Body,
    other: &Face,
    tolerance: Tolerance,
) -> bool {
    for (body, face, partner_body, partner_face) in
        [(first, one, second, other), (second, other, first, one)]
    {
        if let Some((point, _)) = sample_interior_point(body, face, tolerance)
            && let Some(surface) = partner_body.surface(partner_face.surface)
            && let Some(projection) =
                surface.closest_point(point, partner_face.domain, tolerance.linear().max(1e-9))
            && projection.distance <= (tolerance.linear() * 100.0).max(1e-9)
            && crate::classify::point_in_face_uv(
                partner_body,
                partner_face,
                (projection.u, projection.v),
                tolerance,
            )
        {
            return true;
        }
    }
    !rims_into(second, other, first, one, tolerance).is_empty()
        || !rims_into(first, one, second, other, tolerance).is_empty()
}

/// The rims of one face that run through another: the cuts a coincident pair states on it.
///
/// A coplanar pair states no curve of its own — the two patches are one surface — so the only
/// places the overlap can end are the other face's boundary. A rim that runs along this face's own
/// boundary divides nothing, and the whole-face case states no cut at all.
pub(super) fn rims_into(
    body: &Body,
    face: &Face,
    other: &Body,
    other_face: &Face,
    tolerance: Tolerance,
) -> Vec<SplitCurve> {
    let mut cuts = Vec::new();
    let Some(surface) = body.surface(face.surface) else {
        return cuts;
    };
    let Some(extent) = rim_extent(body, face) else {
        return cuts;
    };
    for loop_ in &other_face.loops {
        for coedge in &loop_.coedges {
            let Some(edge) = other.edge(coedge.edge) else {
                continue;
            };
            let Some(curve) = other.curve(edge.curve) else {
                continue;
            };
            let Some(pcurve) = pcurve::curve_on(surface, curve)
                .or_else(|| sampled_pcurve(surface, curve, tolerance))
            else {
                continue;
            };
            if !pcurve::agrees(surface, curve, &pcurve, tolerance.linear()) {
                continue;
            }
            if !cut_through_face(body, face, &pcurve, extent * 1e-3, tolerance) {
                continue;
            }
            push_unique_cut(
                &mut cuts,
                SplitCurve::new(curve.clone(), pcurve, curve.is_closed()),
                tolerance,
            );
        }
    }
    cuts
}

/// The parameter box a face's own rims state, for a chart read as a box.
///
/// A torus and a surface of revolution are meshed and weighed over the box their face states, not
/// over its loops, so a piece of one has to say which piece of the chart it is. Its rims are that
/// statement in the chart's own parameters. A direction the rim walks a whole turn of is the whole
/// period, and the box is stated only when every rim sample stands on one of its sides: a curved
/// trim is not a box, and claiming one would claim material the face does not have.
pub(super) fn stated_box(body: &Body, face: &Face, tolerance: Tolerance) -> Option<Domain> {
    let surface = body.surface(face.surface)?;
    let mut points: Vec<Point2> = Vec::new();
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let pcurve = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))?;
            for step in 0..=32 {
                points.push(pcurve.point_at(step as f64 / 32.0));
            }
        }
    }
    if points.len() < 3 {
        return None;
    }
    let low = points
        .iter()
        .fold(Point2::new(f64::MAX, f64::MAX), |low, p| {
            Point2::new(low.x.min(p.x), low.y.min(p.y))
        });
    let high = points
        .iter()
        .fold(Point2::new(f64::MIN, f64::MIN), |high, p| {
            Point2::new(high.x.max(p.x), high.y.max(p.y))
        });
    let (period_u, period_v) = crate::surface_eval::SurfaceEval::period(surface);
    let span = |low: f64, high: f64, period: Option<f64>| -> Option<(f64, f64)> {
        match period {
            Some(period) if (high - low - period).abs() <= period * 0.25 => {
                Some((low, low + period))
            }
            _ if high > low => Some((low, high)),
            _ => None,
        }
    };
    let (u0, u1) = span(low.x, high.x, period_u)?;
    let (v0, v1) = span(low.y, high.y, period_v)?;
    let admitted = (u1 - u0).max(v1 - v0) * 1e-3;
    let on_side = points.iter().all(|point| {
        (point.x - u0).abs() <= admitted
            || (point.x - u1).abs() <= admitted
            || (point.y - v0).abs() <= admitted
            || (point.y - v1).abs() <= admitted
    });
    let _ = tolerance;
    on_side.then(|| Domain::new(u0, u1, v0, v1))
}

/// Whether a cut's parameter image divides a face, rather than running along its rim or outside it.
///
/// The test is the face itself: the region must lie on **both** sides of the cut where the cut
/// stands. A cut that only touches the boundary has its region on one side only, and one outside
/// the region has it on neither.
pub(super) fn cut_through_face(
    body: &Body,
    face: &Face,
    pcurve: &PCurve,
    step: f64,
    tolerance: Tolerance,
) -> bool {
    // A face whose chart is read as a box — a torus, a surface of revolution, a whole patch — has
    // no rim to be inside of: its region is the box it states, and the loops are the seam it closes
    // through. Every other face is its trim, and the box only says how far the chart reaches.
    let trim = crate::classify::PreparedFaceTrim::new(body, face, tolerance);
    let inside = |point: Point2| {
        if let Some(trim) = &trim {
            return trim.contains_uv((point.x, point.y));
        }
        face.domain.is_some_and(|domain| {
            let admitted = (domain.u1 - domain.u0).max(domain.v1 - domain.v0) * 1e-6;
            (domain.u0 - admitted..=domain.u1 + admitted).contains(&point.x)
                && (domain.v0 - admitted..=domain.v1 + admitted).contains(&point.y)
        })
    };
    // Anywhere along it is enough: a cut that crosses one piece of a chart crosses the whole chart,
    // and the piece it was handed is only the part of it this face states.
    for sample in 1..32 {
        let at = sample as f64 / 32.0;
        let point = pcurve.point_at(at);
        let ahead = pcurve.point_at((at + 0.01_f64).min(1.0));
        let (dx, dy) = (ahead.x - point.x, ahead.y - point.y);
        let length = dx.hypot(dy);
        if length <= f64::MIN_POSITIVE {
            continue;
        }
        let step = trim
            .as_ref()
            .map_or(step, |t| t.probe_step((point.x, point.y), step));
        let normal = Point2::new(-dy / length * step, dx / length * step);
        if inside(Point2::new(point.x + normal.x, point.y + normal.y))
            && inside(Point2::new(point.x - normal.x, point.y - normal.y))
        {
            return true;
        }
    }
    false
}

/// The diagonal of the box a face's own rim statements span in its parameters.
pub(super) fn rim_extent(body: &Body, face: &Face) -> Option<f64> {
    let (mut low, mut high) = (
        Point2::new(f64::MAX, f64::MAX),
        Point2::new(f64::MIN, f64::MIN),
    );
    let mut found = false;
    for loop_ in &face.loops {
        for coedge in &loop_.coedges {
            let Some(pcurve) = coedge
                .pcurve
                .clone()
                .or_else(|| pcurve::for_coedge(body, face.surface, coedge.edge))
            else {
                continue;
            };
            for step in 0..=8 {
                let point = pcurve.point_at(step as f64 / 8.0);
                low = Point2::new(low.x.min(point.x), low.y.min(point.y));
                high = Point2::new(high.x.max(point.x), high.y.max(point.y));
                found = true;
            }
        }
    }
    found.then(|| (high.x - low.x).hypot(high.y - low.y))
}

/// Whether two curves are one run, in the same direction or the opposite one.
pub(super) fn curve_direction(a: &CurveDef, b: &CurveDef, tolerance: Tolerance) -> Option<bool> {
    let scale = a
        .point_at(0.0)
        .distance(Point3::new(0.0, 0.0, 0.0))
        .max(b.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)))
        .max(1.0);
    let admitted = (tolerance.linear() * 10.0).max(scale * 1e-9);
    let forward = (0..=8).all(|step| {
        let t = step as f64 / 8.0;
        a.point_at(t).distance(b.point_at(t)) <= admitted
    });
    if forward {
        return Some(true);
    }
    let reversed = (0..=8).all(|step| {
        let t = step as f64 / 8.0;
        a.point_at(t).distance(b.point_at(1.0 - t)) <= admitted
    });
    reversed.then_some(false)
}

pub(super) fn curve_contained_in(inner: &CurveDef, outer: &CurveDef, tolerance: Tolerance) -> bool {
    let scale = inner
        .point_at(0.0)
        .distance(Point3::new(0.0, 0.0, 0.0))
        .max(outer.point_at(0.0).distance(Point3::new(0.0, 0.0, 0.0)))
        .max(1.0);
    let admitted = (tolerance.linear() * 10.0).max(scale * 1e-9);
    curve_along(inner, outer, admitted)
}

pub(super) fn push_unique_cut(
    cuts: &mut Vec<SplitCurve>,
    candidate: SplitCurve,
    tolerance: Tolerance,
) {
    for stated in cuts.iter_mut() {
        if curve_direction(&stated.curve_3d, &candidate.curve_3d, tolerance).is_some() {
            if !stated.closed && candidate.closed {
                *stated = candidate;
            }
            return;
        }
        if curve_contained_in(&candidate.curve_3d, &stated.curve_3d, tolerance) {
            return;
        }
        if curve_contained_in(&stated.curve_3d, &candidate.curve_3d, tolerance) {
            *stated = candidate;
            return;
        }
    }
    cuts.push(candidate);
}

#[test]
fn restating_a_ring_follows_the_coedge_in_both_directions() {
    let tol = Tolerance::default();
    let centre = Point3::new(0., 0., 0.);
    let normal = Vector3::new(0., 0., 1.);
    let plane = SurfaceDef::Plane {
        origin: centre,
        normal,
    };
    let mut sheet = SheetParts::new(plane, None, Sense::Forward, tol, tol);
    let ring = CurveDef::circle(centre, normal, 2.);
    let seam = sheet.vertex(ring.point_at(0.));
    let edge = sheet.edge(ring, [seam, seam]);
    sheet.face(vec![(vec![(edge, Sense::Forward)], false)]);
    let body = sheet.finish();
    let mut rim = body.shells[0].faces[0].loops[0].clone();
    for (sense, expected) in [(Sense::Forward, 1.), (Sense::Reversed, -1.)] {
        rim.coedges[0].sense = sense;
        let (_, c) = loop_circle(&body, &rim, tol).expect("one rim");
        let a = c.point_at(0.) - centre;
        let b = c.point_at(0.25) - centre;
        assert!((a.cross(b).dot(normal) - 4. * expected).abs() < tol.linear());
    }
}

#[test]
fn a_section_split_between_a_spline_and_an_arc_keeps_one_circle() {
    let tol = Tolerance::default();
    let centre = Point3::default();
    let normal = Vector3::new(0., 0., 1.);
    let plane = SurfaceDef::Plane {
        origin: centre,
        normal,
    };
    // The rational basis is nonnegative and sums to one. Raising the
    // three interior controls by less than the linear tolerance keeps
    // every point within that budget. Fitting to a cluster of adjacent
    // points can still move the centre outside it.
    for rise in [0., 0.9 * tol.linear()] {
        let mut sheet = SheetParts::new(plane.clone(), None, Sense::Forward, tol, tol);
        // Two rational quarter turns followed by the analytic lower half.
        let p = |x, y| Point3::new(x, y, 0.);
        let (a, b) = (p(1., 0.), p(-1., 0.));
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let upper = cadio_model::NurbsCurve::new(
            2,
            vec![a, p(1., 1. + rise), p(0., 1. + rise), p(-1., 1. + rise), b],
            vec![1., w, 1., w, 1.],
            vec![0., 0., 0., 0.5, 0.5, 1., 1., 1.],
        )
        .expect("semicircle");
        let lower = CurveDef::arc_between(centre, normal, 1., b, a, true);
        let ends = [sheet.vertex(a), sheet.vertex(b)];
        let first = sheet.edge(CurveDef::Nurbs(upper), ends);
        let second = sheet.edge(lower, [ends[1], ends[0]]);
        sheet.face(vec![(
            vec![(first, Sense::Forward), (second, Sense::Forward)],
            false,
        )]);
        let body = sheet.finish();
        let rim = &body.shells[0].faces[0].loops[0];
        let (_, circle) = loop_circle(&body, rim, tol).expect("complete mixed section");
        // The restated circle chooses a canonical seam. Its centre, radius
        // and traversal are independent of that choice.
        let start = circle.point_at(0.);
        let quarter = circle.point_at(0.25);
        let fitted = start.midpoint(circle.point_at(0.5));
        assert!(fitted.distance(centre) <= tol.linear());
        assert!((start.distance(fitted) - 1.).abs() <= tol.linear());
        assert!(((start - fitted).cross(quarter - fitted).dot(normal) - 1.).abs() <= tol.linear());
    }
}

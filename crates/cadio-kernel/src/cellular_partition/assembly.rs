//! Non-manifold assembly and selective cell reassembly for cellular partitions.

use super::*;

fn origin_matches_rules(origin: &CellOrigin, rules: &[SelectiveKeepRule]) -> bool {
    let mut keep_origin_filters: Vec<&BTreeSet<usize>> = Vec::new();
    for rule in rules {
        match rule {
            SelectiveKeepRule::ExcludeOrigins(set) => {
                if !origin.body_indices.is_disjoint(set) {
                    return false;
                }
            }
            SelectiveKeepRule::KeepOrigins(set) => keep_origin_filters.push(set),
            _ => {}
        }
    }
    if keep_origin_filters.is_empty() {
        return true;
    }
    keep_origin_filters
        .into_iter()
        .any(|set| set.iter().all(|idx| origin.body_indices.contains(idx)))
}

fn assemble_sheet_bodies(sheets: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut surfaces = Vec::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut faces = Vec::new();

    for sheet in sheets {
        let surf_offset = surfaces.len();
        surfaces.extend(sheet.surfaces.iter().cloned());
        let curve_offset = curves.len();
        curves.extend(sheet.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &sheet.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        let mut emap = BTreeMap::new();
        for e in &sheet.edges {
            let ne = builder.id();
            emap.insert(e.id.value(), ne);
            edges.push(Edge {
                id: ne,
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
        for sh in &sheet.shells {
            for f in &sh.faces {
                let loops = f
                    .loops
                    .iter()
                    .map(|l| Loop {
                        coedges: l
                            .coedges
                            .iter()
                            .map(|c| Coedge {
                                edge: emap[&c.edge.value()],
                                sense: c.sense,
                                pcurve: c.pcurve.clone(),
                            })
                            .collect(),
                        internal: l.internal,
                        split: l.split,
                    })
                    .collect();
                faces.push(Face {
                    id: builder.id(),
                    surface: SurfaceRef(f.surface.0 + surf_offset),
                    sense: f.sense,
                    loops,
                    domain: f.domain,
                    tolerance: f.tolerance,
                });
            }
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn assemble_wire_bodies(wires: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();

    for wire in wires {
        let curve_offset = curves.len();
        curves.extend(wire.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &wire.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        for e in &wire.edges {
            edges.push(Edge {
                id: builder.id(),
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        surfaces: Vec::new(),
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn combine_multi_shell_solid(bodies: &[&Body], tolerance: Tolerance) -> Result<Body, KernelError> {
    let mut builder = Builder::new();
    let mut surfaces = Vec::new();
    let mut curves = Vec::new();
    let mut vertices = Vec::new();
    let mut edges = Vec::new();
    let mut shells = Vec::new();

    for solid in bodies {
        let surf_offset = surfaces.len();
        surfaces.extend(solid.surfaces.iter().cloned());
        let curve_offset = curves.len();
        curves.extend(solid.curves.iter().cloned());
        let mut vmap = BTreeMap::new();
        for v in &solid.vertices {
            let nv = builder.id();
            vmap.insert(v.id.value(), nv);
            vertices.push(Vertex {
                id: nv,
                point: v.point,
                tolerance: v.tolerance,
            });
        }
        let mut emap = BTreeMap::new();
        for e in &solid.edges {
            let ne = builder.id();
            emap.insert(e.id.value(), ne);
            edges.push(Edge {
                id: ne,
                curve: CurveRef(e.curve.0 + curve_offset),
                vertices: [vmap[&e.vertices[0].value()], vmap[&e.vertices[1].value()]],
                tolerance: e.tolerance,
            });
        }
        for sh in &solid.shells {
            let faces = sh
                .faces
                .iter()
                .map(|f| Face {
                    id: builder.id(),
                    surface: SurfaceRef(f.surface.0 + surf_offset),
                    sense: f.sense,
                    loops: f
                        .loops
                        .iter()
                        .map(|l| Loop {
                            coedges: l
                                .coedges
                                .iter()
                                .map(|c| Coedge {
                                    edge: emap[&c.edge.value()],
                                    sense: c.sense,
                                    pcurve: c.pcurve.clone(),
                                })
                                .collect(),
                            internal: l.internal,
                            split: l.split,
                        })
                        .collect(),
                    domain: f.domain,
                    tolerance: f.tolerance,
                })
                .collect();
            shells.push(Shell::new(faces));
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::Solid,
        sweep: None,
        shells,
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn reverse_pcurve(pc: &PCurve) -> PCurve {
    match pc {
        PCurve::Line2 { from, to } => PCurve::Line2 {
            from: *to,
            to: *from,
        },
        PCurve::Circle2 {
            centre,
            radius,
            start,
            span,
        } => PCurve::Circle2 {
            centre: *centre,
            radius: *radius,
            start: start + span,
            span: -span,
        },
        PCurve::Ellipse2 {
            centre,
            x_axis,
            major,
            minor,
            start,
            span,
        } => PCurve::Ellipse2 {
            centre: *centre,
            x_axis: *x_axis,
            major: *major,
            minor: *minor,
            start: start + span,
            span: -span,
        },
        PCurve::Nurbs2(nurbs) => {
            let mut control = nurbs.control.clone();
            control.reverse();
            let mut weights = nurbs.weights.clone();
            weights.reverse();
            let k_min = nurbs.knots.first().copied().unwrap_or(0.0);
            let k_max = nurbs.knots.last().copied().unwrap_or(1.0);
            let knots = nurbs
                .knots
                .iter()
                .rev()
                .map(|&k| k_max + k_min - k)
                .collect();
            PCurve::Nurbs2(NurbsCurve2 {
                degree: nurbs.degree,
                control,
                weights,
                knots,
            })
        }
    }
}

fn sorted_outer_edge_ids(face: &Face) -> Vec<u64> {
    let mut ids: Vec<u64> = face
        .loops
        .first()
        .map(|l| l.coedges.iter().map(|c| c.edge.value()).collect())
        .unwrap_or_default();
    ids.sort_unstable();
    ids
}

fn face_sample_point(face: &Face, edges: &[Edge], curves: &[CurveDef]) -> Option<Point3> {
    let coedges = &face.loops.first()?.coedges;
    if coedges.is_empty() {
        return None;
    }
    let mut sum = Vector3::new(0.0, 0.0, 0.0);
    let mut count = 0usize;
    for c in coedges {
        if let Some(edge) = edges.iter().find(|e| e.id == c.edge) {
            let p = curves[edge.curve.0].point_at(0.5);
            sum = sum + Vector3::from(p);
            count += 1;
        }
    }
    (count > 0).then(|| Point3::new(0.0, 0.0, 0.0) + sum * (1.0 / count as f64))
}

fn surfaces_coincident_at(a: &SurfaceDef, b: &SurfaceDef, sample: Point3, tol: f64) -> bool {
    match (a, b) {
        (
            SurfaceDef::Plane {
                origin: oa,
                normal: na,
            },
            SurfaceDef::Plane {
                origin: ob,
                normal: nb,
            },
        ) => {
            let (Some(ua), Some(ub)) = (na.normalized(), nb.normalized()) else {
                return false;
            };
            if ua.dot(ub).abs() < 1.0 - 1e-4 {
                return false;
            }
            (Vector3::from(*oa) - Vector3::from(*ob)).dot(ub).abs() <= tol * 4.0
        }
        _ => {
            let reach = tol.max(1e-6);
            let da = SurfaceEval::closest_point(a, sample, None, reach)
                .map(|p| p.distance)
                .unwrap_or(f64::INFINITY);
            let db = SurfaceEval::closest_point(b, sample, None, reach)
                .map(|p| p.distance)
                .unwrap_or(f64::INFINITY);
            da <= tol * 4.0 && db <= tol * 4.0
        }
    }
}

fn assemble_non_manifold_from_bodies(
    bodies: &[&Body],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    valid_tolerance(tolerance)?;
    if bodies.is_empty() {
        return Err(refuse(
            "non-manifold assembly requires at least one volume or sheet cell".to_owned(),
        ));
    }

    let mut builder = Builder::new();
    let mut surfaces: Vec<SurfaceDef> = Vec::new();
    let mut curves: Vec<CurveDef> = Vec::new();
    let mut vertices: Vec<Vertex> = Vec::new();
    let mut edges: Vec<Edge> = Vec::new();
    let mut edge_buckets: BTreeMap<(u64, u64), Vec<usize>> = BTreeMap::new();
    let mut faces: Vec<Face> = Vec::new();
    let mut face_buckets: BTreeMap<Vec<u64>, Vec<usize>> = BTreeMap::new();

    for body in bodies {
        let mut vmap: BTreeMap<u64, usize> = BTreeMap::new();
        for v in &body.vertices {
            let existing = vertices
                .iter()
                .position(|ex| ex.point.distance(v.point) <= tolerance.linear());
            let idx = if let Some(idx) = existing {
                vertices[idx].tolerance.widen_linear(v.tolerance.linear());
                idx
            } else {
                let idx = vertices.len();
                vertices.push(Vertex {
                    id: builder.id(),
                    point: v.point,
                    tolerance: v.tolerance,
                });
                idx
            };
            vmap.insert(v.id.value(), idx);
        }

        let mut emap: BTreeMap<u64, (EntityId, bool)> = BTreeMap::new();
        for e in &body.edges {
            let v0_idx = vmap[&e.vertices[0].value()];
            let v1_idx = vmap[&e.vertices[1].value()];
            let v0 = vertices[v0_idx].id;
            let v1 = vertices[v1_idx].id;
            let key = if v0.value() <= v1.value() {
                (v0.value(), v1.value())
            } else {
                (v1.value(), v0.value())
            };
            let src_curve = &body.curves[e.curve.0];
            let mid = src_curve.point_at(0.5);
            let q1 = src_curve.point_at(0.25);
            let q3 = src_curve.point_at(0.75);

            let mut matched: Option<(usize, bool)> = None;
            if let Some(candidates) = edge_buckets.get(&key) {
                for &cand_idx in candidates {
                    let cand_edge = &edges[cand_idx];
                    let cand_curve = &curves[cand_edge.curve.0];
                    let merge_tol = tolerance
                        .linear()
                        .max(cand_edge.tolerance.linear())
                        .max(e.tolerance.linear())
                        * 2.0;
                    if cand_curve.point_at(0.5).distance(mid) > merge_tol {
                        continue;
                    }
                    let same_endpoints = cand_edge.vertices == [v0, v1];
                    let rev_endpoints = cand_edge.vertices == [v1, v0];
                    if same_endpoints && cand_curve.point_at(0.25).distance(q1) <= merge_tol {
                        matched = Some((cand_idx, false));
                        break;
                    }
                    if rev_endpoints && cand_curve.point_at(0.25).distance(q3) <= merge_tol {
                        matched = Some((cand_idx, true));
                        break;
                    }
                }
            }

            let (edge_id, flipped) = if let Some((cand_idx, flipped)) = matched {
                edges[cand_idx].tolerance.widen_linear(e.tolerance.linear());
                (edges[cand_idx].id, flipped)
            } else {
                let c_idx = curves.len();
                curves.push(src_curve.clone());
                let new_id = builder.id();
                let e_idx = edges.len();
                edges.push(Edge {
                    id: new_id,
                    curve: CurveRef(c_idx),
                    vertices: [v0, v1],
                    tolerance: e.tolerance,
                });
                edge_buckets.entry(key).or_default().push(e_idx);
                (new_id, false)
            };
            emap.insert(e.id.value(), (edge_id, flipped));
        }

        for sh in &body.shells {
            for f in &sh.faces {
                let src_surface = &body.surfaces[f.surface.0];
                let loops: Vec<Loop> = f
                    .loops
                    .iter()
                    .map(|l| Loop {
                        coedges: l
                            .coedges
                            .iter()
                            .map(|c| {
                                let (merged_edge_id, flipped) = emap[&c.edge.value()];
                                let sense = if flipped {
                                    flip_sense(c.sense)
                                } else {
                                    c.sense
                                };
                                let pcurve = c
                                    .pcurve
                                    .as_ref()
                                    .zip(edges.iter().find(|ed| ed.id == merged_edge_id))
                                    .and_then(|(pc, merged_edge)| {
                                        let candidate = if flipped {
                                            reverse_pcurve(pc)
                                        } else {
                                            pc.clone()
                                        };
                                        pcurve::agrees(
                                            src_surface,
                                            &curves[merged_edge.curve.0],
                                            &candidate,
                                            merged_edge.tolerance.linear(),
                                        )
                                        .then_some(candidate)
                                    });
                                Coedge {
                                    edge: merged_edge_id,
                                    sense,
                                    pcurve,
                                }
                            })
                            .collect(),
                        internal: l.internal,
                        split: l.split,
                    })
                    .collect();

                let mut candidate_face = Face {
                    id: builder.id(),
                    surface: SurfaceRef(0),
                    sense: f.sense,
                    loops,
                    domain: f.domain,
                    tolerance: f.tolerance,
                };
                let edge_key = sorted_outer_edge_ids(&candidate_face);
                let sample = face_sample_point(&candidate_face, &edges, &curves);
                let is_duplicate = sample.is_some_and(|pt| {
                    face_buckets.get(&edge_key).is_some_and(|existing_indices| {
                        existing_indices.iter().any(|&ex_idx| {
                            let ex_surf = &surfaces[faces[ex_idx].surface.0];
                            surfaces_coincident_at(ex_surf, src_surface, pt, tolerance.linear())
                        })
                    })
                });
                if is_duplicate {
                    continue;
                }

                let surf_idx = surfaces.len();
                surfaces.push(src_surface.clone());
                candidate_face.surface = SurfaceRef(surf_idx);
                let f_idx = faces.len();
                faces.push(candidate_face);
                face_buckets.entry(edge_key).or_default().push(f_idx);
            }
        }
    }

    // Enforce tolerance order: tol(vertex) >= tol(edge) >= tol(face).
    let edge_tols: BTreeMap<u64, f64> = edges
        .iter()
        .map(|e| (e.id.value(), e.tolerance.linear()))
        .collect();
    for face in &mut faces {
        for l in &face.loops {
            for c in &l.coedges {
                if let Some(&etol) = edge_tols.get(&c.edge.value()) {
                    face.tolerance.set_linear(face.tolerance.linear().min(etol));
                }
            }
        }
    }
    let mut vert_min_tol: BTreeMap<u64, f64> = BTreeMap::new();
    for edge in &edges {
        for vid in edge.vertices {
            vert_min_tol
                .entry(vid.value())
                .and_modify(|t| *t = (*t).max(edge.tolerance.linear()))
                .or_insert(edge.tolerance.linear());
        }
    }
    for v in &mut vertices {
        if let Some(&etol) = vert_min_tol.get(&v.id.value()) {
            v.tolerance.widen_linear(etol);
        }
    }

    let body = Body {
        id: builder.id(),
        kind: BodyKind::NonManifold,
        sweep: None,
        shells: vec![Shell::new(faces)],
        surfaces,
        curves,
        edges,
        vertices,
        tolerance,
    };
    validate(&body).map_err(|e| KernelError::InvalidTopology { check: e.check() })?;
    Ok(body)
}

/// Assemble all volume and sheet cells from a [`CellularPartitionResult`] into a single
/// validated [`BodyKind::NonManifold`] complex that shares internal partition faces and seam edges.
pub fn assemble_non_manifold_complex(
    partition: &CellularPartitionResult,
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    let mut bodies: Vec<&Body> =
        Vec::with_capacity(partition.volumes.len() + partition.sheets.len());
    bodies.extend(partition.volumes.iter().map(|v| &v.body));
    bodies.extend(partition.sheets.iter().map(|s| &s.body));
    assemble_non_manifold_from_bodies(&bodies, tolerance)
}

/// Filter and recombine selected cells from a [`CellularPartitionResult`] into one valid [`Body`].
pub fn select_cells(
    partition: &CellularPartitionResult,
    rules: &[SelectiveKeepRule],
    tolerance: Tolerance,
) -> Result<Body, KernelError> {
    valid_tolerance(tolerance)?;

    let has_only_volumes = rules.contains(&SelectiveKeepRule::KeepOnlyVolumes);
    let has_all_volumes = rules.contains(&SelectiveKeepRule::KeepAllVolumes);
    let has_sheets = rules.contains(&SelectiveKeepRule::KeepSheets);
    let has_wires = rules.contains(&SelectiveKeepRule::KeepWires);
    let has_assemble_non_manifold = rules.contains(&SelectiveKeepRule::AssembleNonManifold);
    let has_origin_filter = rules
        .iter()
        .any(|r| matches!(r, SelectiveKeepRule::KeepOrigins(_)));

    let keep_volumes = rules.is_empty()
        || has_only_volumes
        || has_all_volumes
        || has_assemble_non_manifold
        || (has_origin_filter && !has_sheets && !has_wires)
        || (!has_sheets && !has_wires);
    let keep_sheets =
        !has_only_volumes && (has_sheets || has_assemble_non_manifold || has_origin_filter);
    let keep_wires =
        !has_only_volumes && !has_assemble_non_manifold && (has_wires || has_origin_filter);

    let sel_volumes: Vec<&CellVolume> = if keep_volumes {
        partition
            .volumes
            .iter()
            .filter(|v| origin_matches_rules(&v.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    let sel_sheets: Vec<&CellSheet> = if keep_sheets {
        partition
            .sheets
            .iter()
            .filter(|s| {
                has_sheets || has_assemble_non_manifold || origin_matches_rules(&s.origin, rules)
            })
            .filter(|s| origin_matches_rules(&s.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    let sel_wires: Vec<&CellWire> = if keep_wires {
        partition
            .wires
            .iter()
            .filter(|w| has_wires || origin_matches_rules(&w.origin, rules))
            .filter(|w| origin_matches_rules(&w.origin, rules))
            .collect()
    } else {
        Vec::new()
    };

    if has_assemble_non_manifold {
        let mut bodies: Vec<&Body> = Vec::with_capacity(sel_volumes.len() + sel_sheets.len());
        bodies.extend(sel_volumes.iter().map(|v| &v.body));
        bodies.extend(sel_sheets.iter().map(|s| &s.body));
        if bodies.is_empty() {
            return Err(refuse(
                "selective cell rules matched no volume, sheet, or wire cells".to_owned(),
            ));
        }
        return assemble_non_manifold_from_bodies(&bodies, tolerance);
    }

    if !sel_volumes.is_empty() {
        let mut acc = sel_volumes[0].body.clone();
        let mut unmerged: Vec<&Body> = Vec::new();
        for vol in &sel_volumes[1..] {
            if aabb_overlaps(&acc, &vol.body, tolerance.linear() * 8.0)
                && let Ok(fused) = general_fuse_with_options(
                    &acc,
                    &vol.body,
                    BooleanOperation::Union,
                    FuseOptions::default(),
                    tolerance,
                )
            {
                acc = fused.body;
                continue;
            }
            unmerged.push(&vol.body);
        }
        if unmerged.is_empty() {
            return Ok(acc);
        }
        let mut all = Vec::with_capacity(1 + unmerged.len());
        all.push(&acc);
        all.extend(unmerged);
        return combine_multi_shell_solid(&all, tolerance);
    }

    if !sel_sheets.is_empty() {
        let sheet_bodies: Vec<&Body> = sel_sheets.iter().map(|s| &s.body).collect();
        return assemble_sheet_bodies(&sheet_bodies, tolerance);
    }

    if !sel_wires.is_empty() {
        let wire_bodies: Vec<&Body> = sel_wires.iter().map(|w| &w.body).collect();
        return assemble_wire_bodies(&wire_bodies, tolerance);
    }

    Err(refuse(
        "selective cell rules matched no volume, sheet, or wire cells".to_owned(),
    ))
}

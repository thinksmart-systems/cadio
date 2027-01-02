use super::*;

pub(super) enum DefinitionShape {
    /// `(owning_rep_id, geometry_cache_key, shell_refs, force_sheet)`
    Shells(u64, u64, Vec<u64>, bool),
    /// `(owning_rep_id, geometry_cache_key, wire_item_refs)`
    Wire(u64, u64, Vec<u64>),
}

pub(super) type RigidTransform = ([f64; 3], [[f64; 3]; 3], u64);

pub(super) fn named_item(arguments: &str) -> &str {
    arguments_of(inside(arguments))
        .into_iter()
        .next()
        .unwrap_or("")
}

pub(super) fn emit_unit_entities(entities: &mut Entities, file_unit: Unit) -> u64 {
    match file_unit {
        Unit::Millimetre => {
            entities.add_complex("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))")
        }
        Unit::Centimetre => {
            entities.add_complex("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.CENTI.,.METRE.))")
        }
        Unit::Metre => entities.add_complex("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT($,.METRE.))"),
        Unit::Inch => {
            let base = entities.add_complex("(LENGTH_UNIT()NAMED_UNIT(*)SI_UNIT(.MILLI.,.METRE.))");
            let exp = entities.add("DIMENSIONAL_EXPONENTS", "1.0,0.0,0.0,0.0,0.0,0.0,0.0");
            let measure =
                entities.add("MEASURE_WITH_UNIT", format!("LENGTH_MEASURE(25.4),#{base}"));
            entities.add_complex(&format!(
                "(CONVERSION_BASED_UNIT('INCH',#{measure})LENGTH_UNIT()NAMED_UNIT(#{exp}))"
            ))
        }
    }
}

pub(super) fn encode_pmi_target(target: &PmiTarget) -> String {
    match target {
        PmiTarget::Product(name) => format!("product:{}", name.replace('\'', "''")),
        PmiTarget::Face(idx) => format!("face:{idx}"),
        PmiTarget::Solid(idx) => format!("solid:{idx}"),
    }
}

pub(super) fn decode_pmi_target(tag: &str, fallback_product: &str) -> PmiTarget {
    if let Some(rest) = tag.strip_prefix("face:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return PmiTarget::Face(idx);
    }
    if let Some(rest) = tag.strip_prefix("solid:")
        && let Ok(idx) = rest.trim().parse::<usize>()
    {
        return PmiTarget::Solid(idx);
    }
    if let Some(rest) = tag.strip_prefix("product:") {
        return PmiTarget::Product(rest.to_owned());
    }
    PmiTarget::Product(if !fallback_product.is_empty() {
        fallback_product.to_owned()
    } else {
        tag.to_owned()
    })
}

pub(super) fn emit_pmi_entities(
    entities: &mut Entities,
    pds: u64,
    unit_ref: u64,
    scale: f64,
    pmi: &StepPmiData,
) -> Result<(), StepError> {
    let mut datum_refs: BTreeMap<String, u64> = BTreeMap::new();
    for datum in &pmi.datums {
        if datum.label.trim().is_empty() {
            return Err(StepError::Unsupported(
                "PMI datum label cannot be empty".to_owned(),
            ));
        }
        let target_tag = encode_pmi_target(&datum.target);
        let dname = datum.name.replace('\'', "''");
        let dlabel = datum.label.replace('\'', "''");
        entities.add(
            "DATUM_FEATURE",
            format!("'{dname}','{target_tag}',#{pds},.T."),
        );
        let d_ref = entities.add(
            "DATUM",
            format!("'{dname}','{target_tag}',#{pds},.F.,'{dlabel}'"),
        );
        datum_refs.insert(datum.label.clone(), d_ref);
    }

    for tol in &pmi.tolerances {
        if !tol.value.is_finite() || tol.value <= 0.0 {
            return Err(StepError::Unsupported(format!(
                "PMI tolerance `{}` value {} must be positive and finite",
                tol.name, tol.value
            )));
        }
        let target_tag = encode_pmi_target(&tol.target);
        let tname = tol.name.replace('\'', "''");
        let aspect = entities.add("SHAPE_ASPECT", format!("'{target_tag}','',#{pds},.T."));
        let scaled_val = tol.value * scale;
        let mag = entities.add(
            "LENGTH_MEASURE_WITH_UNIT",
            format!("LENGTH_MEASURE({}),#{unit_ref}", real(scaled_val)),
        );
        entities.add(
            "VALUE_REPRESENTATION_ITEM",
            format!("'{tname}',LENGTH_MEASURE({})", real(scaled_val)),
        );

        let mut dr_ids = Vec::with_capacity(tol.datum_references.len());
        let mut sorted_refs = tol.datum_references.clone();
        sorted_refs.sort_by_key(|r| r.precedence);
        for dr in &sorted_refs {
            let Some(&d_id) = datum_refs.get(&dr.datum_label) else {
                return Err(StepError::Unsupported(format!(
                    "PMI tolerance `{}` references unknown datum `{}`",
                    tol.name, dr.datum_label
                )));
            };
            dr_ids.push(d_id);
        }

        let entity_name = match tol.kind {
            GeometricToleranceKind::Flatness => "FLATNESS_TOLERANCE",
            GeometricToleranceKind::Perpendicularity => "PERPENDICULARITY_TOLERANCE",
            GeometricToleranceKind::Position => "POSITION_TOLERANCE",
            GeometricToleranceKind::Parallelism => "PARALLELISM_TOLERANCE",
        };

        if dr_ids.is_empty() && matches!(tol.kind, GeometricToleranceKind::Flatness) {
            entities.add(entity_name, format!("'{tname}','',#{mag},#{aspect}"));
        } else {
            entities.add(
                entity_name,
                format!("'{tname}','',#{mag},#{aspect},{}", references(&dr_ids)),
            );
        }
    }
    Ok(())
}

pub(super) fn detect_assembly_cycle(
    node: u64,
    children_by_parent: &BTreeMap<u64, Vec<(u64, u64, String)>>,
    visiting: &mut BTreeSet<u64>,
    visited: &mut BTreeSet<u64>,
) -> Result<(), StepError> {
    if visited.contains(&node) {
        return Ok(());
    }
    visiting.insert(node);
    if let Some(edges) = children_by_parent.get(&node) {
        for (usage, child, _) in edges {
            if visiting.contains(child) {
                return Err(StepError::Unsupported(format!(
                    "NEXT_ASSEMBLY_USAGE_OCCURRENCE #{usage}: cyclic assembly reference \
                     involving product definition #{child}"
                )));
            }
            detect_assembly_cycle(*child, children_by_parent, visiting, visited)?;
        }
    }
    visiting.remove(&node);
    visited.insert(node);
    Ok(())
}

impl Part21 {
    pub(super) fn parse_geometric_tolerance(
        &mut self,
        kind: GeometricToleranceKind,
        arguments: &str,
        line: usize,
    ) -> Result<(), StepError> {
        let malformed = |what: String| StepError::Malformed { line, what };
        let items = named(arguments, 3).map_err(malformed)?;
        let name = unquoted(named_item(arguments));
        let mag_ref = reference_of(items[1]).map_err(malformed)?;
        let aspect_ref = reference_of(items[2]).map_err(malformed)?;
        let datum_refs =
            if items.len() >= 4 && !items[3].trim().is_empty() && items[3].trim() != "$" {
                references_of(items[3]).map_err(malformed)?
            } else {
                Vec::new()
            };
        self.geometric_tolerances
            .push((kind, name, mag_ref, aspect_ref, datum_refs));
        Ok(())
    }

    pub(super) fn unit_scale_for_ref(&self, unit_ref: u64) -> Result<f64, StepError> {
        if let Some(&mm) = self.unit_scales.get(&unit_ref) {
            return Ok(mm);
        }
        if let Some(&measure) = self.conversion_units.get(&unit_ref)
            && let Some(&(value, base)) = self.measures.get(&measure)
            && let Some(&base_mm) = self.unit_scales.get(&base)
        {
            return Ok(value * base_mm);
        }
        self.length_unit()
    }

    pub(super) fn extract_pmi(&self, target_unit: Unit) -> Result<StepPmiData, StepError> {
        let target_mm = millimetres_per(target_unit);
        let fallback_product = self.primary_part_name().unwrap_or_default();

        let mut datums = Vec::new();
        for (name, desc, _of_shape, ident) in self.datums.values() {
            let target = decode_pmi_target(desc, &fallback_product);
            datums.push(StepDatum {
                label: ident.clone(),
                name: name.clone(),
                target,
            });
        }

        let mut tolerances = Vec::new();
        for (kind, name, mag_ref, aspect_ref, datum_refs) in &self.geometric_tolerances {
            let (raw_val, unit_ref) =
                self.length_measures.get(mag_ref).copied().ok_or_else(|| {
                    StepError::Unsupported(format!(
                        "geometric tolerance `{name}` references missing LENGTH_MEASURE_WITH_UNIT #{mag_ref}"
                    ))
                })?;
            let unit_mm = self.unit_scale_for_ref(unit_ref)?;
            let value = raw_val * unit_mm / target_mm;

            let target = if let Some((sa_name, _sa_desc, _)) = self.shape_aspects.get(aspect_ref) {
                decode_pmi_target(sa_name, &fallback_product)
            } else {
                PmiTarget::Product(fallback_product.clone())
            };

            let mut refs = Vec::with_capacity(datum_refs.len());
            for (idx, dr_id) in datum_refs.iter().enumerate() {
                if let Some((_, _, _, ident)) = self.datums.get(dr_id) {
                    refs.push(DatumReference {
                        datum_label: ident.clone(),
                        precedence: idx + 1,
                    });
                }
            }

            tolerances.push(StepGeometricTolerance {
                kind: *kind,
                name: name.clone(),
                value,
                target,
                datum_references: refs,
            });
        }

        Ok(StepPmiData { datums, tolerances })
    }
}

pub(super) fn nurbs_normalize_domain(
    curve: &cadio_model::NurbsCurve,
    start: f64,
    end: f64,
) -> Vec<f64> {
    let k_min = curve.knots.first().copied().unwrap_or(0.0);
    let k_max = curve.knots.last().copied().unwrap_or(1.0);
    let span = (k_max - k_min).max(1e-12);
    let out_span = end - start;
    curve
        .knots
        .iter()
        .map(|&k| start + ((k - k_min) / span) * out_span)
        .collect()
}

pub(super) fn elevate_line_nurbs(
    a: Point3,
    b: Point3,
    target_degree: usize,
) -> Result<cadio_model::NurbsCurve, String> {
    let mut control = Vec::with_capacity(target_degree + 1);
    for i in 0..=target_degree {
        let t = i as f64 / target_degree as f64;
        control.push(Point3::new(
            a.x + (b.x - a.x) * t,
            a.y + (b.y - a.y) * t,
            a.z + (b.z - a.z) * t,
        ));
    }
    let weights = vec![1.0; target_degree + 1];
    let mut knots = vec![0.0; target_degree + 1];
    knots.extend(std::iter::repeat_n(1.0, target_degree + 1));
    cadio_model::NurbsCurve::new(target_degree, control, weights, knots).map_err(|e| e.to_string())
}

pub(super) fn nurbs_concat(
    segments: &[cadio_model::NurbsCurve],
) -> Result<cadio_model::NurbsCurve, String> {
    if segments.is_empty() {
        return Err("empty composite curve".to_owned());
    }
    if segments.len() == 1 {
        return Ok(segments[0].clone());
    }
    let target_degree = segments.iter().map(|s| s.degree).max().unwrap_or(1);
    let mut elevated = Vec::with_capacity(segments.len());
    for seg in segments {
        if seg.degree == target_degree {
            elevated.push(seg.clone());
        } else if seg.degree == 1 && seg.control.len() == 2 {
            elevated.push(elevate_line_nurbs(
                seg.control[0],
                seg.control[1],
                target_degree,
            )?);
        } else if seg.degree == 1 && seg.control.len() > 2 {
            for w in seg.control.windows(2) {
                elevated.push(elevate_line_nurbs(w[0], w[1], target_degree)?);
            }
        } else {
            return Err(format!(
                "cannot merge degree {} segment into degree {} composite curve",
                seg.degree, target_degree
            ));
        }
    }

    let n_segs = elevated.len();
    let mut control = Vec::new();
    let mut weights = Vec::new();
    let mut knots = Vec::new();

    for (idx, seg) in elevated.iter().enumerate() {
        let start = idx as f64 / n_segs as f64;
        let end = (idx + 1) as f64 / n_segs as f64;
        let seg_knots = nurbs_normalize_domain(seg, start, end);
        if idx == 0 {
            control.extend_from_slice(&seg.control);
            weights.extend_from_slice(&seg.weights);
            knots.extend_from_slice(&seg_knots[..seg_knots.len() - 1]);
        } else {
            control.extend_from_slice(&seg.control[1..]);
            weights.extend_from_slice(&seg.weights[1..]);
            knots.extend_from_slice(&seg_knots[target_degree + 1..seg_knots.len() - 1]);
        }
    }
    knots.push(1.0);
    cadio_model::NurbsCurve::new(target_degree, control, weights, knots).map_err(|e| e.to_string())
}

pub(super) fn curve_def_to_nurbs(def: &CurveDef) -> Result<cadio_model::NurbsCurve, String> {
    match def {
        CurveDef::Nurbs(nc) => Ok(nc.clone()),
        CurveDef::Line {
            origin,
            direction,
            length,
        } => {
            let end = *origin + *direction * *length;
            cadio_model::NurbsCurve::new(
                1,
                vec![*origin, end],
                vec![1.0, 1.0],
                vec![0.0, 0.0, 1.0, 1.0],
            )
            .map_err(|e| e.to_string())
        }
        CurveDef::Circle {
            centre,
            normal,
            radius,
            start,
            span,
        } => arc_to_nurbs(
            *centre,
            *normal,
            *radius,
            *radius,
            Vector3::new(1.0, 0.0, 0.0),
            *start,
            *span,
            true,
        ),
        CurveDef::Ellipse {
            centre,
            normal,
            x_axis,
            major,
            minor,
            start,
            span,
        } => arc_to_nurbs(
            *centre, *normal, *major, *minor, *x_axis, *start, *span, false,
        ),
        CurveDef::CylinderSeam { .. } => {
            Err("cylinder seam cannot be converted to NURBS".to_owned())
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn arc_to_nurbs(
    centre: Point3,
    normal: Vector3,
    major: f64,
    minor: f64,
    x_axis: Vector3,
    start: f64,
    span: f64,
    pick_basis: bool,
) -> Result<cadio_model::NurbsCurve, String> {
    let n = normal.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
    let (x_axis, y_axis) = if pick_basis {
        CurveDef::basis(n)
    } else {
        (x_axis, n.cross(x_axis))
    };
    let n_arcs = ((span.abs() / (std::f64::consts::FRAC_PI_2)).ceil() as usize).clamp(1, 8);
    let d_theta = span / n_arcs as f64;
    let half = d_theta * 0.5;
    let w_mid = half.cos();
    let inv_cos = 1.0 / w_mid.max(1e-6);

    let eval_pt =
        |theta: f64| centre + x_axis * (major * theta.cos()) + y_axis * (minor * theta.sin());

    let mut segs = Vec::with_capacity(n_arcs);
    for i in 0..n_arcs {
        let t0 = start + i as f64 * d_theta;
        let t1 = t0 + d_theta;
        let tm = (t0 + t1) * 0.5;
        let p0 = eval_pt(t0);
        let p2 = eval_pt(t1);
        let p1 =
            centre + x_axis * (major * tm.cos() * inv_cos) + y_axis * (minor * tm.sin() * inv_cos);
        segs.push(
            cadio_model::NurbsCurve::new(
                2,
                vec![p0, p1, p2],
                vec![1.0, w_mid.max(1e-6), 1.0],
                vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            )
            .map_err(|e| e.to_string())?,
        );
    }
    nurbs_concat(&segs)
}

pub(super) fn widen_import_tolerances(
    body: &mut Body,
    bounded_tol: f64,
    warnings: &mut Vec<String>,
) {
    let widen = |tol: Tolerance, needed: f64| -> Tolerance {
        let clamped = needed.min(bounded_tol);
        if clamped <= tol.linear() {
            return tol;
        }
        Tolerance::stated(clamped, tol.angular(), tol.resolution().max(clamped)).unwrap_or(tol)
    };

    let mut vertex_index: BTreeMap<EntityId, usize> = BTreeMap::new();
    for (idx, v) in body.vertices.iter().enumerate() {
        vertex_index.insert(v.id, idx);
    }
    let mut edge_index: BTreeMap<EntityId, usize> = BTreeMap::new();
    for (idx, e) in body.edges.iter().enumerate() {
        edge_index.insert(e.id, idx);
    }

    let initial_v_tols: Vec<f64> = body.vertices.iter().map(|v| v.tolerance.linear()).collect();
    let initial_e_tols: Vec<f64> = body.edges.iter().map(|e| e.tolerance.linear()).collect();
    let initial_f_tols: Vec<f64> = body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .map(|f| f.tolerance.linear())
        .collect();

    // 1. Measure VertexOffCurve across all edges (Line, Circle, Ellipse, Nurbs, CylinderSeam).
    // For open edges also include the oriented curve-endpoint distance so exact vertex-pinning
    // consumers (such as analytic spline mass integration) see the true stored endpoint gap.
    for edge in &body.edges {
        let Some(curve) = body.curves.get(edge.curve.0) else {
            continue;
        };
        let open = edge.vertices[0] != edge.vertices[1];
        let mut ends = edge.vertices;
        if open && body.edge_curve_sense(edge) == cadio_model::Sense::Reversed {
            ends.reverse();
        }
        for (end_idx, vid) in ends.into_iter().enumerate() {
            let Some(&v_idx) = vertex_index.get(&vid) else {
                continue;
            };
            let pt = body.vertices[v_idx].point;
            let mut residual = cadio_kernel::validate::distance_to_curve(curve, pt);
            if open {
                let end_dist = curve.point_at(end_idx as f64).distance(pt);
                if end_dist <= bounded_tol {
                    residual = residual.max(end_dist);
                }
            }
            if residual > body.vertices[v_idx].tolerance.linear() && residual <= bounded_tol {
                let needed = (residual * (1.0 + 1e-6) + 1e-12)
                    .min(bounded_tol)
                    .max(residual);
                body.vertices[v_idx].tolerance = widen(body.vertices[v_idx].tolerance, needed);
            }
        }
    }

    // 2. Measure CurveOffSurface across all faces' coedges.
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            let Some(surface) = body.surfaces.get(face.surface.0) else {
                continue;
            };
            let mut projection = None;
            let mut max_surf_res = 0.0_f64;
            let min_nurbs_edge_len = if matches!(surface, SurfaceDef::Nurbs(_)) {
                let mut min_len = f64::INFINITY;
                for loop_ in &face.loops {
                    for coedge in &loop_.coedges {
                        let Some(&e_idx) = edge_index.get(&coedge.edge) else {
                            continue;
                        };
                        let Some(curve) = body.curves.get(body.edges[e_idx].curve.0) else {
                            continue;
                        };
                        let chord = curve.point_at(0.0).distance(curve.point_at(1.0));
                        let len = if chord > 1e-12 {
                            chord
                        } else {
                            (0..4)
                                .map(|k| {
                                    curve
                                        .point_at(k as f64 / 4.0)
                                        .distance(curve.point_at((k + 1) as f64 / 4.0))
                                })
                                .sum()
                        };
                        if len.is_finite() && len > 0.0 {
                            min_len = min_len.min(len);
                        }
                    }
                }
                min_len
            } else {
                f64::INFINITY
            };
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let Some(&e_idx) = edge_index.get(&coedge.edge) else {
                        continue;
                    };
                    let Some(curve) = body.curves.get(body.edges[e_idx].curve.0) else {
                        continue;
                    };
                    if let SurfaceDef::Nurbs(patch) = surface {
                        let projector = projection
                            .get_or_insert_with(|| cadio_kernel::nurbs::TrimProjection::new(patch));
                        if let Some((distance, _)) = projector.curve(curve)
                            && distance <= bounded_tol
                        {
                            // Keep the 1.1 safety factor over the 64-station `TrimProjection`
                            // probe so finer quadrature subdivisions stay within tolerance. When a
                            // rough edge would exceed half the length of an unrelated short edge on
                            // the same face, record it only on that edge instead of widening
                            // `face.tolerance` across every coedge of the face.
                            let needed = (distance * 1.1).min(bounded_tol).max(distance);
                            if needed < min_nurbs_edge_len * 0.5 {
                                max_surf_res = max_surf_res.max(distance);
                            } else if needed > body.edges[e_idx].tolerance.linear() {
                                body.edges[e_idx].tolerance =
                                    widen(body.edges[e_idx].tolerance, needed);
                            }
                        }
                        continue;
                    }
                    for step in 0..=4 {
                        let pt = curve.point_at(step as f64 / 4.0);
                        let dist = match surface {
                            SurfaceDef::Plane { origin, normal } => (Vector3::from(pt)
                                - Vector3::from(*origin))
                            .dot(*normal)
                            .abs(),
                            SurfaceDef::Cylinder {
                                origin,
                                axis,
                                radius,
                            } => {
                                let dir = axis.normalized().unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                                let out = Vector3::from(pt) - Vector3::from(*origin);
                                let radial = (out - dir * out.dot(dir)).length();
                                (radial - radius).abs()
                            }
                            SurfaceDef::Sphere { centre, radius } => {
                                (pt.distance(*centre) - radius).abs()
                            }
                            SurfaceDef::Torus { .. }
                            | SurfaceDef::Extrusion { .. }
                            | SurfaceDef::Revolution { .. }
                            | SurfaceDef::Offset { .. } => {
                                cadio_kernel::surface_eval::SurfaceEval::closest_point(
                                    surface,
                                    pt,
                                    None,
                                    bounded_tol,
                                )
                                .map(|proj| proj.distance)
                                .unwrap_or(0.0)
                            }
                            _ => 0.0,
                        };
                        max_surf_res = max_surf_res.max(dist);
                    }
                }
            }
            if max_surf_res > face.tolerance.linear() && max_surf_res <= bounded_tol {
                let needed = if matches!(surface, SurfaceDef::Nurbs(_)) {
                    (max_surf_res * 1.1).min(bounded_tol).max(max_surf_res)
                } else {
                    (max_surf_res * (1.0 + 1e-6) + 1e-12)
                        .min(bounded_tol)
                        .max(max_surf_res)
                };
                face.tolerance = widen(face.tolerance, needed);
            }
        }
    }

    // 3. Strictly maintain tol(v) >= tol(e) >= tol(f).
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    if let Some(&e_idx) = edge_index.get(&coedge.edge)
                        && body.edges[e_idx].tolerance.linear() < face.tolerance.linear()
                    {
                        body.edges[e_idx].tolerance =
                            widen(body.edges[e_idx].tolerance, face.tolerance.linear());
                    }
                }
            }
        }
    }
    for edge in &body.edges {
        for vid in edge.vertices {
            if let Some(&v_idx) = vertex_index.get(&vid)
                && body.vertices[v_idx].tolerance.linear() < edge.tolerance.linear()
            {
                body.vertices[v_idx].tolerance =
                    widen(body.vertices[v_idx].tolerance, edge.tolerance.linear());
            }
        }
    }

    let mut widened_count = 0usize;
    let mut max_widened = 0.0_f64;
    for (v, init) in body.vertices.iter().zip(initial_v_tols) {
        if v.tolerance.linear() > init {
            widened_count += 1;
            max_widened = max_widened.max(v.tolerance.linear());
        }
    }
    for (e, init) in body.edges.iter().zip(initial_e_tols) {
        if e.tolerance.linear() > init {
            widened_count += 1;
            max_widened = max_widened.max(e.tolerance.linear());
        }
    }
    for (f, init) in body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .zip(initial_f_tols)
    {
        if f.tolerance.linear() > init {
            widened_count += 1;
            max_widened = max_widened.max(f.tolerance.linear());
        }
    }
    if widened_count > 0 {
        warnings.push(format!(
            "tolerance widening: {widened_count} entities widened up to {max_widened:.6} (cap {bounded_tol:.6})"
        ));
    }
}

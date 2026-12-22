use super::*;

impl Part21 {
    fn require_single_part(&self) -> Result<(), StepError> {
        if self.records.values().any(|(kind, _)| {
            matches!(
                kind.as_str(),
                "NEXT_ASSEMBLY_USAGE_OCCURRENCE" | "CONTEXT_DEPENDENT_SHAPE_REPRESENTATION"
            )
        }) {
            return Err(StepError::IsAssembly);
        }
        Ok(())
    }

    /// The body the file states, in `unit`.
    pub(super) fn build(&self, unit: Unit) -> Result<Body, StepError> {
        self.require_single_part()?;
        let body = self.build_shells_unchecked(unit, &self.solids)?;
        cadio_kernel::validate::validate(&body).map_err(|error| {
            StepError::Unsupported(format!(
                "the file rebuilds a body that is not a closed solid: {}",
                error.check()
            ))
        })?;
        Ok(body)
    }

    /// Stage 2 + Stage 3: construct the B-Rep body and collect non-mutating sewing diagnostics.
    pub(super) fn file_uncertainty(&self, target_unit: Unit) -> f64 {
        let mut best = 0.0_f64;
        for (name, arguments) in self.records.values() {
            if name != "UNCERTAINTY_MEASURE_WITH_UNIT" {
                continue;
            }
            let items = arguments_of(inside(arguments));
            if items.len() < 2 {
                continue;
            }
            let Ok(value) = measure_value_of(items[0]) else {
                continue;
            };
            let Ok(unit_ref) = reference_of(items[1]) else {
                continue;
            };
            let base_mm = self
                .unit_scales
                .get(&unit_ref)
                .copied()
                .unwrap_or_else(|| self.length_unit().unwrap_or(1.0));
            let converted = value * base_mm / millimetres_per(target_unit);
            if converted.is_finite() && converted > 0.0 {
                best = best.max(converted);
            }
        }
        best
    }

    pub(super) fn build_with_diagnostic(
        &self,
        unit: Unit,
    ) -> Result<(Body, StepSewingDiagnostic), StepError> {
        self.require_single_part()?;
        if self.solids.is_empty() && !self.surface_models.is_empty() {
            let (mut body, import_warnings) =
                self.build_shells_unchecked_with_warnings(unit, &self.surface_models)?;
            body.kind = BodyKind::Sheet;
            let mut diag = self.diagnose(&body);
            diag.warnings.extend(import_warnings);
            diag.closed = false;
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("sheet validation: {}", err.check()));
            }
            return Ok((body, diag));
        }
        if self.solids.is_empty()
            && self.surface_models.is_empty()
            && !self.non_manifold_rep_items.is_empty()
        {
            let direct_shells: Vec<u64> = self
                .non_manifold_rep_items
                .values()
                .flatten()
                .copied()
                .filter(|item| {
                    self.shells.contains_key(item) || self.oriented_shells.contains_key(item)
                })
                .collect();
            if !direct_shells.is_empty() {
                let (mut body, import_warnings) =
                    self.build_shells_unchecked_with_warnings(unit, &direct_shells)?;
                body.kind = BodyKind::Sheet;
                let mut diag = self.diagnose(&body);
                diag.warnings.extend(import_warnings);
                diag.closed = false;
                if let Err(err) = cadio_kernel::validate::validate(&body) {
                    diag.warnings
                        .push(format!("sheet validation: {}", err.check()));
                }
                return Ok((body, diag));
            }
        }
        if self.solids.is_empty() && !self.wire_items.is_empty() {
            let (body, import_warnings) =
                self.build_wire_unchecked_with_warnings(unit, &self.wire_items)?;
            let mut diag = self.diagnose(&body);
            diag.warnings.extend(import_warnings);
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("wire validation: {}", err.check()));
            }
            return Ok((body, diag));
        }
        if self.solids.is_empty() && !self.tessellated_solid_ids.is_empty() {
            let (mut body, import_warnings) =
                self.build_tessellated_unchecked_with_warnings(unit)?;
            let mut diag = self.diagnose(&body);
            diag.warnings.extend(import_warnings);
            if diag.open_edges > 0 {
                body.kind = BodyKind::Sheet;
                diag.closed = false;
            }
            return Ok((body, diag));
        }
        let (mut body, import_warnings) =
            self.build_shells_unchecked_with_warnings(unit, &self.solids)?;
        let mut diag = self.diagnose(&body);
        diag.warnings.extend(import_warnings);
        if diag.open_edges > 0 {
            body.kind = BodyKind::Sheet;
            if let Err(err) = cadio_kernel::validate::validate(&body) {
                diag.warnings
                    .push(format!("sheet validation: {}", err.check()));
                diag.closed = false;
            }
        } else if let Err(err) = cadio_kernel::validate::validate(&body) {
            diag.warnings
                .push(format!("solid validation: {}", err.check()));
            diag.closed = false;
        }
        Ok((body, diag))
    }

    /// Build a single solid or surface-model body (used for multi-part assemblies), filtering
    /// entity tables to only the entities referenced by `shell_refs`.
    pub(super) fn build_solid_shells(
        &self,
        unit: Unit,
        shell_refs: &[u64],
    ) -> Result<Body, StepError> {
        let mut full = self.build_shells_unchecked(unit, shell_refs)?;
        prune_unused_entities(&mut full);
        cadio_kernel::validate::validate(&full).map_err(|error| {
            StepError::Unsupported(format!(
                "the file rebuilds a body that is not a closed solid: {}",
                error.check()
            ))
        })?;
        Ok(full)
    }

    pub(super) fn build_wire_unchecked_with_warnings(
        &self,
        unit: Unit,
        item_refs: &[u64],
    ) -> Result<(Body, Vec<String>), StepError> {
        let scale = millimetres_per(unit) / self.length_unit()?;
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Wire,
            id: EntityId::new(0),
            sweep: None,
            shells: Vec::new(),
            edges: Vec::new(),
            vertices: Vec::new(),
            surfaces: Vec::new(),
            curves: Vec::new(),
            tolerance: Tolerance::for_scale(1.0),
        };
        body.id = builder.id();

        fn push_wire_vertex(
            builder: &mut Builder,
            vertices: &mut Vec<Vertex>,
            point: Point3,
        ) -> EntityId {
            let id = builder.id();
            vertices.push(Vertex {
                id,
                point,
                tolerance: Tolerance::default(),
            });
            id
        }

        for &item_ref in item_refs {
            if self.points.contains_key(&item_ref) {
                let point = self.point_at(item_ref, scale)?;
                push_wire_vertex(&mut builder, &mut body.vertices, point);
                continue;
            }
            let Some(entity) = self.curve_entity(item_ref).cloned() else {
                return Err(Self::missing(item_ref, "wire curve"));
            };
            let (def, start_pt, end_pt) = match entity {
                CurveEntity::Trimmed {
                    basis,
                    trims,
                    trim_points,
                    sense,
                } => {
                    let mut inner = basis;
                    for _ in 0..8 {
                        if let Some(CurveEntity::Alias { inner: next }) = self.curve_entity(inner) {
                            inner = *next;
                        } else {
                            break;
                        }
                    }
                    let Some(basis_curve) = self.curve_entity(inner).cloned() else {
                        return Err(Self::missing(inner, "trimmed basis curve"));
                    };
                    let p0 = trim_points[0]
                        .map(|r| self.point_at(r, scale))
                        .transpose()?;
                    let p1 = trim_points[1]
                        .map(|r| self.point_at(r, scale))
                        .transpose()?;
                    match basis_curve {
                        CurveEntity::Line { point, vector } => {
                            let origin = self.point_at(point, scale)?;
                            let (dir_ref, mag) = self
                                .vectors
                                .get(&vector)
                                .copied()
                                .ok_or_else(|| Self::missing(vector, "vector"))?;
                            let dir = self.axis_at(dir_ref)?;
                            let step_scale = mag / scale;
                            let from = p0.unwrap_or_else(|| {
                                let t = trims[0].unwrap_or(0.0);
                                origin + dir * (t * step_scale)
                            });
                            let to = p1.unwrap_or_else(|| {
                                let t = trims[1].unwrap_or(1.0);
                                origin + dir * (t * step_scale)
                            });
                            let (from, to) = if sense { (from, to) } else { (to, from) };
                            let line_dir = (to - from).normalized().unwrap_or(dir);
                            (
                                CurveDef::Line {
                                    origin: from,
                                    direction: line_dir,
                                    length: from.distance(to),
                                },
                                from,
                                to,
                            )
                        }
                        CurveEntity::Circle { placement, radius } => {
                            let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                            let radius = radius / scale;
                            let y_axis = normal.cross(x_axis);
                            let angle_scale = self.angle_scale();
                            let from = p0.unwrap_or_else(|| {
                                let t = trims[0].map(|v| v * angle_scale).unwrap_or(0.0);
                                centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                            });
                            let to = p1.unwrap_or_else(|| {
                                let t = trims[1]
                                    .map(|v| v * angle_scale)
                                    .unwrap_or(std::f64::consts::TAU);
                                centre + (x_axis * t.cos() + y_axis * t.sin()) * radius
                            });
                            let def =
                                CurveDef::arc_between(centre, normal, radius, from, to, sense);
                            (def, from, to)
                        }
                        CurveEntity::Ellipse {
                            placement,
                            major,
                            minor,
                        } => {
                            let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                            let (major, minor) = (major / scale, minor / scale);
                            let y_axis = normal.cross(x_axis);
                            let angle_scale = self.angle_scale();
                            let angle = |pt: Point3| {
                                let off = pt - centre;
                                (y_axis.dot(off) / minor).atan2(x_axis.dot(off) / major)
                            };
                            let t0 = trims[0]
                                .map(|v| v * angle_scale)
                                .or_else(|| p0.map(angle))
                                .unwrap_or(0.0);
                            let t1 = trims[1]
                                .map(|v| v * angle_scale)
                                .or_else(|| p1.map(angle))
                                .unwrap_or(std::f64::consts::TAU);
                            let mut span = if sense { t1 - t0 } else { t0 - t1 };
                            if span.abs() <= 1e-9 {
                                span = std::f64::consts::TAU;
                            }
                            while span <= 0.0 {
                                span += std::f64::consts::TAU;
                            }
                            let start_angle = if sense { t0 } else { t1 };
                            let def = CurveDef::Ellipse {
                                centre,
                                normal,
                                x_axis,
                                major,
                                minor,
                                start: start_angle,
                                span,
                            };
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Nurbs {
                            degree,
                            control,
                            weights,
                            multiplicities,
                            knots,
                        } => {
                            let def = self.spline(
                                degree,
                                &control,
                                weights.as_deref(),
                                &multiplicities,
                                &knots,
                                scale,
                            )?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Parabola {
                            placement,
                            focal_dist,
                        } => {
                            let (origin, normal, x_axis) = self.frame_at(placement, scale)?;
                            let y_axis = normal.cross(x_axis);
                            let f = focal_dist / scale;
                            let t0 = if let Some(pt) = p0 {
                                (pt - origin).dot(y_axis) / (2.0 * f)
                            } else if let Some(v) = trims[0] {
                                (v / scale) / (2.0 * f)
                            } else {
                                import_warnings.push(format!(
                                    "wire item #{item_ref}: PARABOLA has no start trim"
                                ));
                                continue;
                            };
                            let t1 = if let Some(pt) = p1 {
                                (pt - origin).dot(y_axis) / (2.0 * f)
                            } else if let Some(v) = trims[1] {
                                (v / scale) / (2.0 * f)
                            } else {
                                import_warnings.push(format!(
                                    "wire item #{item_ref}: PARABOLA has no end trim"
                                ));
                                continue;
                            };
                            let (t0, t1) = if sense { (t0, t1) } else { (t1, t0) };
                            let def = self.parabola_nurbs(
                                inner,
                                placement,
                                focal_dist,
                                None,
                                Some((t0, t1)),
                                scale,
                            )?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::Polyline { points } => {
                            let def = self.polyline_nurbs(inner, &points, scale)?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        CurveEntity::CompositeCurve { segments } => {
                            let def = self.composite_curve_nurbs(inner, &segments, scale)?;
                            let start = def.point_at(0.0);
                            let end = def.point_at(1.0);
                            (def, start, end)
                        }
                        _ => {
                            import_warnings.push(format!(
                                "wire item #{item_ref}: unsupported trimmed basis curve"
                            ));
                            continue;
                        }
                    }
                }
                CurveEntity::Line { point, vector } => {
                    let origin = self.point_at(point, scale)?;
                    let (dir_ref, mag) = self
                        .vectors
                        .get(&vector)
                        .copied()
                        .ok_or_else(|| Self::missing(vector, "vector"))?;
                    let direction = self.axis_at(dir_ref)?;
                    let length = mag / scale;
                    let end = origin + direction * length;
                    (
                        CurveDef::Line {
                            origin,
                            direction,
                            length,
                        },
                        origin,
                        end,
                    )
                }
                CurveEntity::Circle { placement, radius } => {
                    let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                    let radius = radius / scale;
                    let pt = centre + x_axis * radius;
                    let def = CurveDef::arc_between(centre, normal, radius, pt, pt, true);
                    (def, pt, pt)
                }
                CurveEntity::Ellipse {
                    placement,
                    major,
                    minor,
                } => {
                    let (centre, normal, x_axis) = self.frame_at(placement, scale)?;
                    let (major, minor) = (major / scale, minor / scale);
                    let pt = centre + x_axis * major;
                    let def = CurveDef::Ellipse {
                        centre,
                        normal,
                        x_axis,
                        major,
                        minor,
                        start: 0.0,
                        span: std::f64::consts::TAU,
                    };
                    (def, pt, pt)
                }
                CurveEntity::Nurbs {
                    degree,
                    control,
                    weights,
                    multiplicities,
                    knots,
                } => {
                    let def = self.spline(
                        degree,
                        &control,
                        weights.as_deref(),
                        &multiplicities,
                        &knots,
                        scale,
                    )?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::Polyline { points } => {
                    let def = self.polyline_nurbs(item_ref, &points, scale)?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::CompositeCurve { segments } => {
                    let def = self.composite_curve_nurbs(item_ref, &segments, scale)?;
                    let start = def.point_at(0.0);
                    let end = def.point_at(1.0);
                    (def, start, end)
                }
                CurveEntity::Parabola { .. } => {
                    import_warnings
                        .push(format!("wire item #{item_ref}: untrimmed PARABOLA skipped"));
                    continue;
                }
                CurveEntity::Alias { inner } => {
                    import_warnings
                        .push(format!("wire item #{item_ref}: alias to #{inner} skipped"));
                    continue;
                }
            };
            let curve_ref = CurveRef(body.curves.len());
            body.curves.push(def);
            let v0 = push_wire_vertex(&mut builder, &mut body.vertices, start_pt);
            let v1 = if start_pt.distance(end_pt) <= 1e-9 {
                v0
            } else {
                push_wire_vertex(&mut builder, &mut body.vertices, end_pt)
            };
            let edge_id = builder.id();
            body.edges.push(Edge {
                id: edge_id,
                curve: curve_ref,
                vertices: [v0, v1],
                tolerance: Tolerance::default(),
            });
        }

        if body.edges.is_empty() && body.vertices.is_empty() {
            return Err(StepError::Unsupported(
                "GEOMETRIC_CURVE_SET contains no supported wire curves or points".to_owned(),
            ));
        }
        body.tolerance = Tolerance::for_scale(2.0 * body.extent());
        Ok((body, import_warnings))
    }
}

/// Projected signed polygon area of one loop on orthonormal plane axes `(u_axis, v_axis)`.
pub(super) fn loop_projected_signed_area(
    body: &Body,
    loop_: &Loop,
    u_axis: Vector3,
    v_axis: Vector3,
) -> f64 {
    let mut pts2: Vec<(f64, f64)> = Vec::new();
    for coedge in &loop_.coedges {
        let Some(edge) = body.edge(coedge.edge) else {
            continue;
        };
        if let Some(curve) = body.curve(edge.curve) {
            let params: [f64; 4] = match coedge.sense {
                Sense::Forward => [0.0, 0.25, 0.5, 0.75],
                Sense::Reversed => [1.0, 0.75, 0.5, 0.25],
            };
            for t in params {
                let p = Vector3::from(curve.point_at(t));
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        } else {
            let v_id = match coedge.sense {
                Sense::Forward => edge.vertices[0],
                Sense::Reversed => edge.vertices[1],
            };
            if let Some(v) = body.vertex(v_id) {
                let p = Vector3::from(v.point);
                pts2.push((p.dot(u_axis), p.dot(v_axis)));
            }
        }
    }
    if pts2.len() < 3 {
        return 0.0;
    }
    let mut doubled = 0.0;
    for i in 0..pts2.len() {
        let j = (i + 1) % pts2.len();
        doubled += pts2[i].0 * pts2[j].1 - pts2[j].0 * pts2[i].1;
    }
    0.5 * doubled
}

/// Projected unsigned polygon area of one loop on orthonormal plane axes `(u_axis, v_axis)`.
pub(super) fn loop_projected_area(
    body: &Body,
    loop_: &Loop,
    u_axis: Vector3,
    v_axis: Vector3,
) -> f64 {
    loop_projected_signed_area(body, loop_, u_axis, v_axis).abs()
}

fn flip_sense(sense: Sense) -> Sense {
    match sense {
        Sense::Forward => Sense::Reversed,
        Sense::Reversed => Sense::Forward,
    }
}

fn coedge_vertices(body: &Body, coedge: &Coedge) -> Option<(EntityId, EntityId)> {
    let edge = body.edge(coedge.edge)?;
    Some(match coedge.sense {
        Sense::Forward => (edge.vertices[0], edge.vertices[1]),
        Sense::Reversed => (edge.vertices[1], edge.vertices[0]),
    })
}

/// Heal planar inner hole loops whose winding matches their outer boundary (e.g., dirty STEP
/// files where a hole rim was written with the same sense as the outer loop, causing the
/// adjacent cylindrical bore wall's seam loop to wind 4π instead of 0).
///
/// To preserve exact manifold opposite-sense pairing and vertex-to-vertex continuity, an inner
/// loop is flipped together with its matching closed rim sub-chain on the adjacent face.
pub(super) fn heal_inverted_inner_loops(
    body: &Body,
    faces: &mut [Face],
    import_warnings: &mut Vec<String>,
) {
    let area_eps = body.tolerance.resolution().powi(2).max(1e-12);
    let mut flips: Vec<(usize, usize, usize, usize, usize, usize)> = Vec::new();
    // Each entry: (face_idx, inner_loop_idx, sib_face_idx, sib_loop_idx, sib_start, sib_len)

    for (face_idx, face) in faces.iter().enumerate() {
        if face.loops.len() < 2 {
            continue;
        }
        let Some(SurfaceDef::Plane { normal, .. }) = body.surfaces.get(face.surface.0) else {
            continue;
        };
        let Some(n) = normal.normalized() else {
            continue;
        };
        let (u_axis, v_axis) = CurveDef::basis(n);
        let outer_idx = face.loops.iter().position(|l| !l.internal).unwrap_or(0);
        let outer_signed = loop_projected_signed_area(body, &face.loops[outer_idx], u_axis, v_axis);
        if outer_signed.abs() <= area_eps {
            continue;
        }
        for (loop_idx, inner_loop) in face.loops.iter().enumerate() {
            if loop_idx == outer_idx || !inner_loop.internal || inner_loop.coedges.is_empty() {
                continue;
            }
            let inner_signed = loop_projected_signed_area(body, inner_loop, u_axis, v_axis);
            if inner_signed.abs() <= area_eps || outer_signed * inner_signed <= 0.0 {
                continue;
            }
            let edge_set: BTreeSet<EntityId> = inner_loop.coedges.iter().map(|c| c.edge).collect();
            if edge_set.len() != inner_loop.coedges.len() {
                continue;
            }
            // Locate the unique sibling face/loop using all edges of this inverted inner rim.
            let mut candidate: Option<(usize, usize, usize, usize)> = None;
            let mut ambiguous = false;
            for (sib_f, sib_face) in faces.iter().enumerate() {
                if sib_f == face_idx {
                    continue;
                }
                for (sib_l, sib_loop) in sib_face.loops.iter().enumerate() {
                    let matching: Vec<usize> = sib_loop
                        .coedges
                        .iter()
                        .enumerate()
                        .filter_map(|(i, c)| edge_set.contains(&c.edge).then_some(i))
                        .collect();
                    if matching.is_empty() {
                        continue;
                    }
                    if matching.len() != edge_set.len() || candidate.is_some() {
                        ambiguous = true;
                        break;
                    }
                    // Verify matching indices form one contiguous slice in `sib_loop.coedges`
                    // whose start vertex equals its end vertex (a closed rim), so reversing
                    // the slice in place preserves vertex-to-vertex loop connectivity.
                    let is_contiguous = matching.windows(2).all(|w| w[1] == w[0] + 1);
                    if !is_contiguous {
                        ambiguous = true;
                        break;
                    }
                    let start_idx = matching[0];
                    let end_idx = matching[matching.len() - 1];
                    let closed_rim = match (
                        coedge_vertices(body, &sib_loop.coedges[start_idx]),
                        coedge_vertices(body, &sib_loop.coedges[end_idx]),
                    ) {
                        (Some((v_start, _)), Some((_, v_end))) => v_start == v_end,
                        _ => false,
                    };
                    if !closed_rim {
                        ambiguous = true;
                        break;
                    }
                    candidate = Some((sib_f, sib_l, start_idx, matching.len()));
                }
                if ambiguous {
                    break;
                }
            }
            if !ambiguous && let Some((sib_f, sib_l, sib_start, sib_len)) = candidate {
                flips.push((face_idx, loop_idx, sib_f, sib_l, sib_start, sib_len));
            }
        }
    }

    for (face_idx, loop_idx, sib_f, sib_l, sib_start, sib_len) in flips {
        let inner_coedges = &mut faces[face_idx].loops[loop_idx].coedges;
        inner_coedges.reverse();
        for c in inner_coedges.iter_mut() {
            c.sense = flip_sense(c.sense);
            c.pcurve = None;
        }
        let sib_coedges = &mut faces[sib_f].loops[sib_l].coedges;
        let slice = &mut sib_coedges[sib_start..sib_start + sib_len];
        slice.reverse();
        for c in slice.iter_mut() {
            c.sense = flip_sense(c.sense);
            c.pcurve = None;
        }
        import_warnings.push(format!(
            "reversed inverted inner hole loop on face {} and its adjacent rim on face {} to restore manifold winding",
            faces[face_idx].id, faces[sib_f].id
        ));
    }
}

/// Classify outer vs internal hole loops on a multi-loop non-planar face when bounds do not
/// declare `FACE_OUTER_BOUND` (or when a 2-loop non-planar face must distinguish a periodic
/// band from an outer patch with an inner hole).
pub(super) fn classify_non_planar_bounds(
    body: &Body,
    surface_ref: SurfaceRef,
    loops: &mut [Loop],
    outer_flags: &[bool],
) {
    use cadio_kernel::surface_eval::SurfaceEval;

    let all_unbound = outer_flags.iter().all(|outer| !*outer);
    let one_outer = outer_flags.iter().filter(|outer| **outer).count() == 1 && loops.len() == 2;
    if !all_unbound && !one_outer {
        return;
    }
    let Some(surface) = body.surfaces.get(surface_ref.0) else {
        return;
    };
    let (period_u, period_v) = SurfaceEval::period(surface);
    let tol = body.tolerance.linear().max(1e-3);

    let unwrap_step = |raw: f64, prev: f64, period: Option<f64>| -> f64 {
        let Some(p) = period else {
            return raw;
        };
        let mut val = raw;
        while val - prev > 0.5 * p {
            val -= p;
        }
        while prev - val > 0.5 * p {
            val += p;
        }
        val
    };

    let mut wraps: Vec<bool> = Vec::with_capacity(loops.len());
    let mut areas: Vec<f64> = Vec::with_capacity(loops.len());
    for loop_ in loops.iter() {
        let mut pts3: Vec<Point3> = Vec::new();
        for coedge in &loop_.coedges {
            let Some(edge) = body.edge(coedge.edge) else {
                continue;
            };
            if let Some(curve) = body.curve(edge.curve) {
                for step in 0..8 {
                    let frac = step as f64 / 8.0;
                    let t = match coedge.sense {
                        Sense::Forward => frac,
                        Sense::Reversed => 1.0 - frac,
                    };
                    pts3.push(curve.point_at(t));
                }
            }
        }
        if pts3.len() < 3 {
            return;
        }
        let mut uv_pts: Vec<(f64, f64)> = Vec::with_capacity(pts3.len());
        let mut prev: Option<(f64, f64)> = None;
        for pt in &pts3 {
            let Some((raw_u, raw_v)) = SurfaceEval::invert(surface, *pt, None, tol)
                .or_else(|| SurfaceEval::invert(surface, *pt, None, (tol * 100.0).max(0.1)))
            else {
                return;
            };
            let (u, v) = match prev {
                Some((pu, pv)) => (
                    unwrap_step(raw_u, pu, period_u),
                    unwrap_step(raw_v, pv, period_v),
                ),
                None => (raw_u, raw_v),
            };
            prev = Some((u, v));
            uv_pts.push((u, v));
        }
        let (last_u, last_v) = prev.unwrap_or(uv_pts[0]);
        let close_u = unwrap_step(uv_pts[0].0, last_u, period_u);
        let close_v = unwrap_step(uv_pts[0].1, last_v, period_v);
        let wrapped = period_u.is_some_and(|p| (close_u - uv_pts[0].0).abs() > 0.5 * p)
            || period_v.is_some_and(|p| (close_v - uv_pts[0].1).abs() > 0.5 * p);
        wraps.push(wrapped);

        let mut doubled = 0.0;
        for i in 0..uv_pts.len() {
            let j = (i + 1) % uv_pts.len();
            doubled += uv_pts[i].0 * uv_pts[j].1 - uv_pts[j].0 * uv_pts[i].1;
        }
        areas.push(0.5 * doubled.abs());
    }

    if wraps.iter().all(|w| *w) {
        // Periodic band between full-turn rims (e.g. hollow cylinder or cone): all rims are outer.
        return;
    }

    if wraps.iter().any(|w| *w) {
        if let Some(first_wrap) = wraps.iter().position(|w| *w) {
            if first_wrap != 0 {
                loops.rotate_left(first_wrap);
                wraps.rotate_left(first_wrap);
            }
            for (loop_, &w) in loops.iter_mut().zip(wraps.iter()) {
                loop_.internal = !w;
            }
        }
        return;
    }

    if one_outer {
        if let Some(at) = outer_flags.iter().position(|outer| *outer) {
            if at != 0 {
                loops.rotate_left(at);
            }
            loops[0].internal = false;
            for loop_ in loops.iter_mut().skip(1) {
                loop_.internal = true;
            }
        }
        return;
    }

    let mut max_idx = 0usize;
    let mut max_area = areas.first().copied().unwrap_or(0.0);
    for (idx, &area) in areas.iter().enumerate().skip(1) {
        if area > max_area {
            max_area = area;
            max_idx = idx;
        }
    }
    if max_area > 0.0 {
        if max_idx != 0 {
            loops.rotate_left(max_idx);
            areas.rotate_left(max_idx);
        }
        loops[0].internal = false;
        for (loop_, &area) in loops.iter_mut().zip(areas.iter()).skip(1) {
            if area < max_area * (1.0 - 1e-6) {
                loop_.internal = true;
            }
        }
    }
}

pub(super) fn diagnose_body(body: &Body) -> StepSewingDiagnostic {
    if body.kind == BodyKind::Wire {
        return StepSewingDiagnostic {
            total_edges: body.edges.len(),
            paired_edges: 0,
            open_edges: 0,
            closed: false,
            warnings: Vec::new(),
        };
    }
    let mut forward: BTreeMap<u64, usize> = BTreeMap::new();
    let mut reversed: BTreeMap<u64, usize> = BTreeMap::new();
    let mut used_edges: BTreeSet<u64> = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge.value());
                    match coedge.sense {
                        Sense::Forward => *forward.entry(coedge.edge.value()).or_default() += 1,
                        Sense::Reversed => *reversed.entry(coedge.edge.value()).or_default() += 1,
                    }
                }
            }
        }
    }
    let total_edges = used_edges.len().max(body.edges.len());
    let mut paired_edges = 0usize;
    let mut open_edges = 0usize;
    let mut warnings = Vec::new();
    for edge in &body.edges {
        let f = forward.get(&edge.id.value()).copied().unwrap_or(0);
        let r = reversed.get(&edge.id.value()).copied().unwrap_or(0);
        let total = f + r;
        if total == 2 && f == 1 && r == 1 {
            paired_edges += 1;
        } else if total == 1 {
            open_edges += 1;
        } else if total == 0 {
            open_edges += 1;
            warnings.push(format!("edge {} is unused by any face loop", edge.id));
        } else {
            warnings.push(format!(
                "edge {} has non-manifold or same-sense uses ({f} forward, {r} reversed)",
                edge.id
            ));
        }
    }
    if open_edges > 0 {
        warnings.push(format!(
            "{open_edges} open boundary edge(s) detected; shell is not closed (requires kernel healing)"
        ));
    }
    StepSewingDiagnostic {
        total_edges,
        paired_edges,
        open_edges,
        closed: open_edges == 0
            && paired_edges == total_edges
            && total_edges > 0
            && warnings.is_empty(),
        warnings,
    }
}

pub(super) fn prune_unused_entities(body: &mut Body) {
    let mut used_edges = BTreeSet::new();
    let mut used_surfaces = BTreeSet::new();
    for shell in &body.shells {
        for face in &shell.faces {
            used_surfaces.insert(face.surface.0);
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    used_edges.insert(coedge.edge);
                }
            }
        }
    }
    body.edges.retain(|e| used_edges.contains(&e.id));
    let mut used_vertices = BTreeSet::new();
    let mut used_curves = BTreeSet::new();
    for edge in &body.edges {
        used_vertices.insert(edge.vertices[0]);
        used_vertices.insert(edge.vertices[1]);
        used_curves.insert(edge.curve.0);
    }
    body.vertices.retain(|v| used_vertices.contains(&v.id));

    let mut curve_remap = BTreeMap::new();
    let mut new_curves = Vec::new();
    for (idx, curve) in body.curves.drain(..).enumerate() {
        if used_curves.contains(&idx) {
            curve_remap.insert(idx, CurveRef(new_curves.len()));
            new_curves.push(curve);
        }
    }
    body.curves = new_curves;
    for edge in &mut body.edges {
        if let Some(&mapped) = curve_remap.get(&edge.curve.0) {
            edge.curve = mapped;
        }
    }

    let mut surface_remap = BTreeMap::new();
    let mut new_surfaces = Vec::new();
    for (idx, surface) in body.surfaces.drain(..).enumerate() {
        if used_surfaces.contains(&idx) {
            surface_remap.insert(idx, SurfaceRef(new_surfaces.len()));
            new_surfaces.push(surface);
        }
    }
    body.surfaces = new_surfaces;
    for shell in &mut body.shells {
        for face in &mut shell.faces {
            if let Some(&mapped) = surface_remap.get(&face.surface.0) {
                face.surface = mapped;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    pub(super) fn a_statement_ends_where_the_syntax_says_and_not_inside_a_string_or_a_comment() {
        let file = "#1=CIRCLE('a;b',#2);\n/* a comment; with a semicolon */\n#3=PLANE('',#4);\n";
        let read = statements(file);
        assert_eq!(read.len(), 2, "{read:?}");
        assert_eq!(read[0].0, 1);
        assert_eq!(read[0].1, "#1=CIRCLE('a;b',#2)");
        assert_eq!(read[1].0, 3, "the comment's newline still counts");
        assert_eq!(read[1].1, "#3=PLANE('',#4)");
    }

    #[test]
    pub(super) fn a_written_number_is_the_number_it_came_from() {
        for value in [0.1, 1.0 / 3.0, 25.4, -0.0, 1e-7, 2000.0] {
            assert_eq!(number_of(&real(value)).unwrap(), value, "{}", real(value));
            assert!(real(value).contains('.'), "{} reads as a real", real(value));
        }
    }
}

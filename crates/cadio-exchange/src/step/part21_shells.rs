use super::part21_geom::bounded_spline;
use super::*;

impl Part21 {
    pub(super) fn build_shells_unchecked(
        &self,
        unit: Unit,
        shell_refs: &[u64],
    ) -> Result<Body, StepError> {
        self.build_shells_unchecked_with_warnings(unit, shell_refs)
            .map(|(body, _)| body)
    }

    pub(super) fn build_shells_unchecked_with_warnings(
        &self,
        unit: Unit,
        shell_refs: &[u64],
    ) -> Result<(Body, Vec<String>), StepError> {
        let scale = millimetres_per(unit) / self.length_unit()?;
        self.build_shells_with_scale_and_warnings(unit, scale, shell_refs)
    }

    pub(super) fn build_shells_with_scale_and_warnings(
        &self,
        unit: Unit,
        scale: f64,
        shell_refs: &[u64],
    ) -> Result<(Body, Vec<String>), StepError> {
        let bounded_tol = self
            .file_uncertainty(unit)
            .max(0.05 / millimetres_per(unit));
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Solid,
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

        let mut vertex_ids = BTreeMap::new();
        let mut vertex_points = BTreeMap::new();
        let mut vertex_indices = BTreeMap::new();
        for (number, point) in &self.vertices {
            let point = self.point_at(*point, scale)?;
            let id = builder.id();
            vertex_indices.insert(id, body.vertices.len());
            body.vertices.push(Vertex {
                id,
                point,
                tolerance: Tolerance::default(),
            });
            vertex_ids.insert(*number, id);
            vertex_points.insert(*number, point);
        }

        let point_of = |number: u64| {
            vertex_points
                .get(&number)
                .copied()
                .ok_or_else(|| Self::missing(number, "vertex"))
        };
        let id_of = |number: u64| {
            vertex_ids
                .get(&number)
                .copied()
                .ok_or_else(|| Self::missing(number, "vertex"))
        };

        let mut resolved: BTreeMap<u64, CurveEntity> = BTreeMap::new();
        // The curve a wrapper ultimately states, so the wrapper and the curve inside it are **one**
        // body curve: a file that names the same geometry twice states one edge curve, not two.
        let mut roots: BTreeMap<u64, u64> = BTreeMap::new();
        for (number, curve) in &self.curves {
            let mut current = curve.clone();
            let mut root = *number;
            let mut seen = BTreeSet::new();
            while let CurveEntity::Alias { inner } = current {
                if !seen.insert(inner) || seen.len() > 8 {
                    return Err(StepError::Unsupported(format!(
                        "CURVE #{number} is stated as a wrapper of #{inner}, and the chain of \
                         wrappers comes back to itself"
                    )));
                }
                root = inner;
                current = self
                    .curves
                    .iter()
                    .find(|(n, _)| *n == inner)
                    .map(|(_, c)| c.clone())
                    .ok_or_else(|| {
                        StepError::Unsupported(format!(
                            "CURVE #{number} wraps #{inner}, and the file has no such curve"
                        ))
                    })?;
            }
            resolved.insert(*number, current);
            roots.insert(*number, root);
        }

        // The 2D curves a pcurve's representation states are curves too, but they are not body
        // geometry: they are read by `pcurve_of` against the face's surface.
        let mut pcurve_curves: BTreeSet<u64> = BTreeSet::new();
        for [_, definition] in self.pcurves.values() {
            for item in self.definitions.get(definition).into_iter().flatten() {
                let mut current = *item;
                for _ in 0..8 {
                    if !pcurve_curves.insert(current) {
                        break;
                    }
                    match self.curve_entity(current) {
                        Some(CurveEntity::Trimmed { basis, .. }) => current = *basis,
                        _ => break,
                    }
                }
            }
        }

        let widen_tol = |tol: Tolerance, needed: f64| -> Tolerance {
            if needed <= tol.linear() {
                return tol;
            }
            Tolerance::stated(needed, tol.angular(), tol.resolution().max(needed)).unwrap_or(tol)
        };

        // Build each edge's curve oriented along `edge.vertices[0] -> edge.vertices[1]`
        // (`from -> to`). When `EDGE_CURVE.same_sense` is `.F.`, the STEP curve runs `to -> from`,
        // so we reverse analytic normals or NURBS parameterization so Cadio's invariant
        // (`curve(0) == vertices[0]`, `curve(1) == vertices[1]`) holds uniformly.
        let mut surface_ids = BTreeMap::new();
        for (number, surface) in &self.surfaces {
            let definition = resolve_surface(self, *number, surface, scale)?;
            surface_ids.insert(*number, SurfaceRef(body.surfaces.len()));
            body.surfaces.push(definition);
        }

        type EdgeCurveKey = (u64, bool, EntityId, EntityId);
        let mut widened_curve_tols: BTreeMap<usize, f64> = BTreeMap::new();
        let mut built_edge_curves: BTreeMap<EdgeCurveKey, CurveRef> = BTreeMap::new();
        let mut edge_curve_numbers: BTreeMap<u64, u64> = BTreeMap::new();
        let mut edge_same_sense: BTreeMap<u64, bool> = BTreeMap::new();
        let mut edge_ids = BTreeMap::new();

        // Bound only the curves used by this definition. A remote edge
        // must neither invalidate this shell nor change its tolerances.
        // The shell walk below diagnoses missing references.
        let used_edges: BTreeSet<_> = shell_refs
            .iter()
            .map(|shell| self.oriented_shells.get(shell).map_or(*shell, |s| s.0))
            .filter_map(|shell| self.shells.get(&shell))
            .flatten()
            .filter_map(|face| self.faces.get(face))
            .flat_map(|face| &face.bounds)
            .filter_map(|bound| self.bounds.get(bound))
            .filter_map(|bound| self.loops.get(&bound.loop_of_coedges))
            .flatten()
            .filter_map(|oriented| self.oriented.get(oriented).map(|e| e.0))
            .collect();
        for edge in &self.edges {
            let id = builder.id();
            if !used_edges.contains(&edge.number) {
                continue;
            }
            let [one, two] = edge.vertices;
            let from = point_of(one)?;
            let to = point_of(two)?;
            let v_from = id_of(one)?;
            let v_to = id_of(two)?;
            edge_curve_numbers.insert(edge.number, edge.curve);
            edge_same_sense.insert(edge.number, edge.same_sense);

            let root = roots.get(&edge.curve).copied().ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE #{} is not on a curve this subset reads",
                    edge.number
                ))
            })?;
            if pcurve_curves.contains(&root) {
                return Err(StepError::Unsupported(format!(
                    "EDGE_CURVE #{} references a 2D pcurve #{root} directly",
                    edge.number
                )));
            }
            let curve_entity = resolved.get(&root).ok_or_else(|| {
                StepError::Unsupported(format!(
                    "EDGE_CURVE #{} is not on a curve this subset reads",
                    edge.number
                ))
            })?;
            // EDGE_CURVEs may bound different intervals of one basis curve.
            let cache_key = (root, edge.same_sense, v_from, v_to);
            let curve = if let Some(&existing) = built_edge_curves.get(&cache_key) {
                existing
            } else {
                let mut curve_edge_tol: Option<f64> = None;
                let definition = match curve_entity.clone() {
                    CurveEntity::Alias { inner } => {
                        return Err(StepError::Unsupported(format!(
                            "CURVE #{root} is still a wrapper of #{inner} after resolution"
                        )));
                    }
                    CurveEntity::Trimmed {
                        basis,
                        trims,
                        trim_points,
                        sense,
                    } => {
                        let (def, needed) = self.resolve_edge_trimmed_curve(
                            edge.number,
                            root,
                            basis,
                            trims,
                            trim_points,
                            sense,
                            edge.same_sense,
                            from,
                            to,
                            scale,
                            bounded_tol,
                        )?;
                        curve_edge_tol = needed;
                        def
                    }
                    CurveEntity::Offset3d {
                        basis,
                        distance,
                        ref_direction,
                    } => {
                        let (def, needed) = self.resolve_edge_offset_curve_3d(
                            edge.number,
                            root,
                            basis,
                            distance,
                            ref_direction,
                            edge.same_sense,
                            from,
                            to,
                            scale,
                            bounded_tol,
                        )?;
                        curve_edge_tol = needed;
                        def
                    }
                    CurveEntity::Parabola {
                        placement,
                        focal_dist,
                    } => self.parabola_nurbs(
                        root,
                        placement,
                        focal_dist,
                        Some((from, to)),
                        None,
                        scale,
                    )?,
                    CurveEntity::Hyperbola {
                        placement,
                        semi_axis,
                        semi_imag_axis,
                    } => {
                        let (def, max_residual, end_residuals) = self.resolve_edge_hyperbola(
                            root,
                            placement,
                            semi_axis,
                            semi_imag_axis,
                            from,
                            to,
                            scale,
                            bounded_tol,
                        )?;
                        for (idx, residual) in end_residuals.into_iter().enumerate() {
                            if let Some(res) = residual {
                                let vid = if idx == 0 { v_from } else { v_to };
                                if let Some(&v_idx) = vertex_indices.get(&vid) {
                                    body.vertices[v_idx].tolerance =
                                        widen_tol(body.vertices[v_idx].tolerance, res * 1.1);
                                }
                            }
                        }
                        if max_residual > 1e-6 {
                            import_warnings.push(format!(
                                "HYPERBOLA #{root}: endpoint residual {max_residual:.3e} widened \
                                 tolerance"
                            ));
                            curve_edge_tol = Some(max_residual * 1.1);
                        }
                        def
                    }
                    CurveEntity::Polyline { points } => {
                        let def = self.polyline_nurbs(root, &points, scale)?;
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
                    }
                    CurveEntity::CompositeCurve { segments } => {
                        let def = self.composite_curve_nurbs(root, &segments, scale)?;
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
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
                        if edge.same_sense {
                            def
                        } else {
                            reverse_curve_def(&def, bounded_tol)?
                        }
                    }
                    CurveEntity::Line { point, vector } => {
                        if let Some(direction) = (to - from).normalized() {
                            CurveDef::Line {
                                origin: from,
                                direction,
                                length: from.distance(to),
                            }
                        } else {
                            let origin = self.point_at(point, scale)?;
                            let (direction, magnitude) = self
                                .vectors
                                .get(&vector)
                                .copied()
                                .ok_or_else(|| Self::missing(vector, "vector"))?;
                            let dir = self.axis_at(direction)?;
                            let len = magnitude / scale;
                            if edge.same_sense {
                                CurveDef::Line {
                                    origin,
                                    direction: dir,
                                    length: len,
                                }
                            } else {
                                CurveDef::Line {
                                    origin: origin + dir * len,
                                    direction: dir * -1.0,
                                    length: len,
                                }
                            }
                        }
                    }
                    CurveEntity::Ellipse {
                        placement,
                        major,
                        minor,
                    } => {
                        let (centre, raw_normal, x_axis) = self.frame_at(placement, scale)?;
                        let normal = if edge.same_sense {
                            raw_normal
                        } else {
                            raw_normal * -1.0
                        };
                        let (major, minor) = (major / scale, minor / scale);
                        let y_axis = normal.cross(x_axis);
                        let angle = |point: Point3| {
                            let offset = point - centre;
                            (y_axis.dot(offset) / minor).atan2(x_axis.dot(offset) / major)
                        };
                        let strict_limit = major.abs().max(1.0) * 1e-9;
                        let mut max_residual = 0.0_f64;
                        for (idx, end) in [from, to].into_iter().enumerate() {
                            let theta = angle(end);
                            let on_ellipse = centre
                                + x_axis * (major * theta.cos())
                                + y_axis * (minor * theta.sin());
                            let residual = end.distance(on_ellipse);
                            if residual > strict_limit {
                                if residual > bounded_tol {
                                    return Err(StepError::Unsupported(format!(
                                        "ELLIPSE #{root}: vertex off curve (an edge ends {residual} \
                                         off the ellipse, major={major}, minor={minor})"
                                    )));
                                }
                                let needed = residual * 1.1;
                                let vid = if idx == 0 { v_from } else { v_to };
                                if let Some(&v_idx) = vertex_indices.get(&vid) {
                                    body.vertices[v_idx].tolerance =
                                        widen_tol(body.vertices[v_idx].tolerance, needed);
                                }
                                max_residual = max_residual.max(residual);
                            }
                        }
                        if max_residual > 1e-6 {
                            import_warnings.push(format!(
                                "ELLIPSE #{root}: endpoint residual {max_residual:.3e} widened \
                                 tolerance"
                            ));
                            curve_edge_tol = Some(max_residual * 1.1);
                        }
                        let start = angle(from);
                        let mut span = angle(to) - start;
                        if from.distance(to) <= minor.abs().max(1.0) * 1e-9 {
                            span = std::f64::consts::TAU;
                        }
                        while span <= 0.0 {
                            span += std::f64::consts::TAU;
                        }
                        CurveDef::Ellipse {
                            centre,
                            normal,
                            x_axis,
                            major,
                            minor,
                            start,
                            span,
                        }
                    }
                    CurveEntity::Circle { placement, radius } => {
                        let (centre, raw_normal) = self.placement_at(placement, scale)?;
                        let normal = if edge.same_sense {
                            raw_normal
                        } else {
                            raw_normal * -1.0
                        };
                        let radius = radius / scale;
                        let strict_limit = radius.abs().max(1.0) * 1e-9;
                        let mut max_residual = 0.0_f64;
                        for (idx, end) in [from, to].into_iter().enumerate() {
                            let residual = (end.distance(centre) - radius).abs();
                            if residual > strict_limit {
                                if residual > bounded_tol {
                                    return Err(StepError::Unsupported(format!(
                                        "CIRCLE #{root}: an edge ends {distance} from its centre, \
                                         which is not its radius {radius}",
                                        distance = end.distance(centre)
                                    )));
                                }
                                let needed = residual * 1.1;
                                let vid = if idx == 0 { v_from } else { v_to };
                                if let Some(&v_idx) = vertex_indices.get(&vid) {
                                    body.vertices[v_idx].tolerance =
                                        widen_tol(body.vertices[v_idx].tolerance, needed);
                                }
                                max_residual = max_residual.max(residual);
                            }
                        }
                        if max_residual > 1e-6 {
                            import_warnings.push(format!(
                                "CIRCLE #{root}: endpoint residual {max_residual:.3e} widened \
                                 tolerance"
                            ));
                            curve_edge_tol = Some(max_residual * 1.1);
                        }
                        CurveDef::arc_between(centre, normal, radius, from, to, true)
                    }
                };
                let reference = CurveRef(body.curves.len());
                let definition = match definition {
                    CurveDef::Nurbs(spline) if v_from != v_to => {
                        CurveDef::Nurbs(bounded_spline(spline, from, to, bounded_tol, edge.number)?)
                    }
                    other => other,
                };
                body.curves.push(definition);
                if let Some(tol) = curve_edge_tol {
                    widened_curve_tols.insert(reference.0, tol);
                }
                built_edge_curves.insert(cache_key, reference);
                reference
            };

            let mut edge_tol = Tolerance::default();
            if let Some(&needed) = widened_curve_tols.get(&curve.0) {
                edge_tol = widen_tol(edge_tol, needed);
                for vid in [v_from, v_to] {
                    if let Some(&v_idx) = vertex_indices.get(&vid) {
                        body.vertices[v_idx].tolerance =
                            widen_tol(body.vertices[v_idx].tolerance, needed);
                    }
                }
            }
            body.edges.push(Edge {
                id,
                curve,
                vertices: [v_from, v_to],
                tolerance: edge_tol,
            });
            edge_ids.insert(edge.number, id);
        }

        // Bind roles before resolving oriented shells. An oriented use and the
        // CLOSED_SHELL it reverses have distinct identities in the source.
        let mut boundaries = BTreeMap::new();
        if shell_refs.len() > 1 {
            let selected: BTreeSet<_> = shell_refs.iter().copied().collect();
            for shells in self.solid_shells.values() {
                let Some((&outer, voids)) = shells.split_first() else {
                    continue;
                };
                if !selected.contains(&outer) {
                    continue;
                }
                let solid = builder.id();
                if boundaries
                    .insert(outer, SolidBoundary::Outer(solid))
                    .is_some()
                {
                    return Err(StepError::Unsupported(
                        "a shell belongs to multiple STEP solids".into(),
                    ));
                }
                for &inner in voids {
                    if !selected.contains(&inner)
                        || !matches!(self.oriented_shells.get(&inner), Some((_, false)))
                        || boundaries
                            .insert(inner, SolidBoundary::Void(solid))
                            .is_some()
                    {
                        return Err(StepError::Unsupported(format!(
                            "BREP_WITH_VOIDS: invalid inner shell #{inner}"
                        )));
                    }
                }
            }
        }
        for shell_ref in shell_refs {
            let (actual_shell_ref, flip_shell) = match self.oriented_shells.get(shell_ref) {
                Some(&(target, orientation)) => (target, !orientation),
                None => (*shell_ref, false),
            };
            let face_refs = self
                .shells
                .get(&actual_shell_ref)
                .ok_or_else(|| Self::missing(actual_shell_ref, "shell"))?;
            let mut faces = Vec::with_capacity(face_refs.len());
            let mut cone_apex_splits: Vec<(usize, EntityId)> = Vec::new();
            for face_ref in face_refs {
                let face = self
                    .faces
                    .get(face_ref)
                    .ok_or_else(|| Self::missing(*face_ref, "face"))?;
                if face.bounds.is_empty() {
                    return Err(StepError::Unsupported(format!(
                        "ADVANCED_FACE #{face_ref} has no bound, so it has no boundary"
                    )));
                }
                let mut loops = Vec::with_capacity(face.bounds.len());
                let mut outer_flags: Vec<bool> = Vec::with_capacity(face.bounds.len());
                let mut saw_vertex_loop = false;
                let mut vertex_loop_refs: Vec<u64> = Vec::new();
                for bound_ref in &face.bounds {
                    let bound = self
                        .bounds
                        .get(bound_ref)
                        .ok_or_else(|| Self::missing(*bound_ref, "bound"))?;
                    if let Some(&vertex_ref) = self.vertex_loops.get(&bound.loop_of_coedges) {
                        if !vertex_ids.contains_key(&vertex_ref) {
                            return Err(Self::missing(vertex_ref, "VERTEX_POINT"));
                        }
                        saw_vertex_loop = true;
                        vertex_loop_refs.push(vertex_ref);
                        continue;
                    }
                    let oriented_refs = self
                        .loops
                        .get(&bound.loop_of_coedges)
                        .ok_or_else(|| Self::missing(bound.loop_of_coedges, "loop"))?;
                    let mut coedges = Vec::with_capacity(oriented_refs.len());
                    let mut seam_choices: Vec<Vec<PCurve>> =
                        Vec::with_capacity(oriented_refs.len());
                    for oriented_ref in oriented_refs {
                        let (edge_ref, orientation) = self
                            .oriented
                            .get(oriented_ref)
                            .copied()
                            .ok_or_else(|| Self::missing(*oriented_ref, "ORIENTED_EDGE"))?;
                        let edge = edge_ids
                            .get(&edge_ref)
                            .copied()
                            .ok_or_else(|| Self::missing(edge_ref, "edge"))?;
                        let mut matches = Vec::new();
                        if let Some(curve_number) = edge_curve_numbers.get(&edge_ref) {
                            let found = body.edge(edge);
                            let edge_curve =
                                found.and_then(|found| body.curve(found.curve)).cloned();
                            let tolerance = found
                                .map(|found| found.tolerance.linear())
                                .unwrap_or_else(|| Tolerance::default().linear());
                            let surface_definition = surface_ids
                                .get(&face.surface)
                                .and_then(|reference| body.surface(*reference))
                                .cloned();
                            if let (Some(edge_curve), Some(surface_definition)) =
                                (edge_curve, surface_definition)
                            {
                                let same_sense =
                                    edge_same_sense.get(&edge_ref).copied().unwrap_or(true);
                                matches = self.extract_surface_pcurves(
                                    *curve_number,
                                    face.surface,
                                    &surface_definition,
                                    &edge_curve,
                                    same_sense,
                                    scale,
                                    tolerance,
                                    &mut import_warnings,
                                )?;
                            }
                        }
                        let pcurve = if matches.len() == 1 {
                            Some(matches[0].clone())
                        } else {
                            None
                        };
                        seam_choices.push(matches);
                        coedges.push(Coedge {
                            pcurve,
                            edge,
                            sense: if orientation {
                                Sense::Forward
                            } else {
                                Sense::Reversed
                            },
                        });
                    }
                    // An inverted shell reverses the face and its boundary walk
                    // together. Reversing only the face selects the opposite band.
                    if bound.oriented == flip_shell {
                        coedges.reverse();
                        seam_choices.reverse();
                        for coedge in &mut coedges {
                            coedge.sense = coedge.sense.flipped();
                        }
                    }
                    let count = coedges.len();
                    let was_seam: Vec<bool> = seam_choices.iter().map(|c| c.len() >= 2).collect();
                    for idx in 0..count {
                        if coedges[idx].pcurve.is_some() || !was_seam[idx] {
                            continue;
                        }
                        let oriented_ends = |p: &PCurve, sense: Sense| match sense {
                            Sense::Forward => (p.point_at(0.0), p.point_at(1.0)),
                            Sense::Reversed => (p.point_at(1.0), p.point_at(0.0)),
                        };
                        let prev = (idx + count - 1) % count;
                        let next = (idx + 1) % count;
                        let prev_end = (!was_seam[prev])
                            .then(|| {
                                coedges[prev]
                                    .pcurve
                                    .as_ref()
                                    .map(|p| oriented_ends(p, coedges[prev].sense).1)
                            })
                            .flatten();
                        let next_start = (!was_seam[next])
                            .then(|| {
                                coedges[next]
                                    .pcurve
                                    .as_ref()
                                    .map(|p| oriented_ends(p, coedges[next].sense).0)
                            })
                            .flatten();
                        let sense = coedges[idx].sense;
                        if prev_end.is_none()
                            && next_start.is_none()
                            && seam_choices[idx].len() >= 2
                        {
                            // Pure-seam loop (e.g. closed torus): pair distinct seam branches across
                            // opposite-sense coedges of the same edge rather than collapsing both onto
                            // the same boundary.
                            let edge_id = coedges[idx].edge;
                            let already_used = coedges[..idx]
                                .iter()
                                .filter(|c| c.edge == edge_id)
                                .filter_map(|c| c.pcurve.as_ref())
                                .collect::<Vec<_>>();
                            if let Some(unused) = seam_choices[idx]
                                .iter()
                                .find(|cand| !already_used.contains(cand))
                            {
                                coedges[idx].pcurve = Some(unused.clone());
                                continue;
                            }
                        }
                        if let Some(best) = seam_choices[idx].iter().min_by(|a, b| {
                            let score = |cand: &PCurve| {
                                let (st, en) = oriented_ends(cand, sense);
                                prev_end.map_or(0.0, |pe| st.distance(pe))
                                    + next_start.map_or(0.0, |ns| en.distance(ns))
                            };
                            score(a)
                                .partial_cmp(&score(b))
                                .unwrap_or(std::cmp::Ordering::Equal)
                        }) {
                            coedges[idx].pcurve = Some(best.clone());
                        }
                    }
                    outer_flags.push(bound.outer);
                    loops.push(Loop {
                        internal: false,
                        split: None,
                        coedges,
                    });
                }
                let surface = surface_ids
                    .get(&face.surface)
                    .copied()
                    .ok_or_else(|| Self::missing(face.surface, "surface"))?;
                let plane_normal = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Plane { normal, .. }) => Some(normal),
                    _ => None,
                };
                let planar = plane_normal.is_some();
                if outer_flags.iter().filter(|outer| **outer).count() == 1
                    && outer_flags.len() > 1
                    && (planar || outer_flags.len() > 2)
                {
                    let at = outer_flags.iter().position(|outer| *outer).unwrap_or(0);
                    if at != 0 {
                        loops.rotate_left(at);
                    }
                    for loop_ in loops.iter_mut().skip(1) {
                        loop_.internal = true;
                    }
                } else if planar
                    && loops.len() > 1
                    && outer_flags.iter().all(|outer| !*outer)
                    && let Some(normal) = plane_normal
                {
                    let (u_axis, v_axis) = CurveDef::basis(normal);
                    let mut areas: Vec<f64> = loops
                        .iter()
                        .map(|l| loop_projected_area(&body, l, u_axis, v_axis))
                        .collect();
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
                } else if !planar && loops.len() > 1 {
                    classify_non_planar_bounds(&body, surface, &mut loops, &outer_flags);
                }
                if loops.is_empty() && saw_vertex_loop {
                    let mut synthesized = false;
                    let sphere_params = match body.surfaces.get(surface.0) {
                        Some(&SurfaceDef::Sphere { centre, radius }) => Some((centre, radius)),
                        _ => None,
                    };
                    if let Some((centre, radius)) = sphere_params
                        && let Some(&v_ref) = vertex_loop_refs.first()
                        && let Some(&v_id) = vertex_ids.get(&v_ref)
                        && let Some(v_point) = body.vertex(v_id).map(|v| v.point)
                    {
                        let radial = (v_point - centre)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 0.0, 1.0));
                        let tangent = CurveDef::basis(radial).0;
                        let circle_normal = radial
                            .cross(tangent)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                        let (bx, by) = CurveDef::basis(circle_normal);
                        let start = radial.dot(by).atan2(radial.dot(bx));
                        // The seam starts and ends at the same vertex, so its geometry
                        // is a complete great circle. It does not trim the sphere.
                        let span = std::f64::consts::TAU;
                        let curve_ref = CurveRef(body.curves.len());
                        body.curves.push(CurveDef::Circle {
                            centre,
                            normal: circle_normal,
                            radius,
                            start,
                            span,
                        });
                        let edge_id = builder.id();
                        body.edges.push(Edge {
                            id: edge_id,
                            curve: curve_ref,
                            vertices: [v_id, v_id],
                            tolerance: Tolerance::default(),
                        });
                        loops.push(Loop {
                            internal: false,
                            split: None,
                            coedges: vec![
                                Coedge {
                                    pcurve: None,
                                    edge: edge_id,
                                    sense: Sense::Forward,
                                },
                                Coedge {
                                    pcurve: None,
                                    edge: edge_id,
                                    sense: Sense::Reversed,
                                },
                            ],
                        });
                        synthesized = true;
                    }
                    import_warnings.push(if synthesized {
                        format!(
                            "ADVANCED_FACE #{face_ref}: only degenerate VERTEX_LOOP bounds (synthesized closed-sphere seam)"
                        )
                    } else {
                        format!(
                            "ADVANCED_FACE #{face_ref}: only degenerate VERTEX_LOOP bounds"
                        )
                    });
                }
                let torus_params = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Torus {
                        centre,
                        axis,
                        major_radius,
                        minor_radius,
                    }) => Some((centre, axis, major_radius, minor_radius)),
                    _ => None,
                };
                if let Some((centre, axis, major_radius, minor_radius)) = torus_params {
                    let is_closed_circle = |edge_id: EntityId| -> Option<EntityId> {
                        let edge = body.edge(edge_id)?;
                        if edge.vertices[0] != edge.vertices[1] {
                            return None;
                        }
                        matches!(body.curve(edge.curve)?, CurveDef::Circle { .. })
                            .then_some(edge.vertices[0])
                    };
                    let seam_vertex = if loops.len() == 1 && loops[0].coedges.len() == 2 {
                        let c0 = &loops[0].coedges[0];
                        let c1 = &loops[0].coedges[1];
                        if c0.edge != c1.edge
                            && let (Some(v0), Some(v1)) =
                                (is_closed_circle(c0.edge), is_closed_circle(c1.edge))
                            && v0 == v1
                        {
                            Some(v0)
                        } else {
                            None
                        }
                    } else if loops.len() == 2
                        && loops[0].coedges.len() == 1
                        && loops[1].coedges.len() == 1
                    {
                        let c0 = &loops[0].coedges[0];
                        let c1 = &loops[1].coedges[0];
                        if c0.edge != c1.edge
                            && let (Some(v0), Some(v1)) =
                                (is_closed_circle(c0.edge), is_closed_circle(c1.edge))
                            && v0 == v1
                        {
                            Some(v0)
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(v_id) = seam_vertex
                        && let Some(v_point) = body.vertex(v_id).map(|v| v.point)
                        && let Some(axis_unit) = axis.normalized()
                    {
                        // Construct a tiny minor-circle seam edge at `v_point` lying exactly on the
                        // torus: `validate` accepts its paired F/R uses, `heal_body` keeps it above
                        // `min_edge_length`, and `tessellate` falls through to the full closed torus
                        // `parameter_grid`.
                        let from_centre = v_point - centre;
                        let radial_dir = (from_centre - axis_unit * from_centre.dot(axis_unit))
                            .normalized()
                            .unwrap_or_else(|| CurveDef::basis(axis_unit).0);
                        let tube_centre = centre + radial_dir * major_radius;
                        let minor_normal = axis_unit
                            .cross(radial_dir)
                            .normalized()
                            .unwrap_or(Vector3::new(0.0, 1.0, 0.0));
                        let minor_vec = (v_point - tube_centre).normalized().unwrap_or(radial_dir);
                        let (bx, by) = CurveDef::basis(minor_normal);
                        let start = minor_vec.dot(by).atan2(minor_vec.dot(bx));
                        let span = (1e-5 / minor_radius).clamp(1e-7, 1e-4);
                        let curve_ref = CurveRef(body.curves.len());
                        body.curves.push(CurveDef::Circle {
                            centre: tube_centre,
                            normal: minor_normal,
                            radius: minor_radius,
                            start,
                            span,
                        });
                        let seam_edge_id = builder.id();
                        body.edges.push(Edge {
                            id: seam_edge_id,
                            curve: curve_ref,
                            vertices: [v_id, v_id],
                            tolerance: Tolerance::default(),
                        });
                        loops = vec![Loop {
                            internal: false,
                            split: None,
                            coedges: vec![
                                Coedge {
                                    pcurve: None,
                                    edge: seam_edge_id,
                                    sense: Sense::Forward,
                                },
                                Coedge {
                                    pcurve: None,
                                    edge: seam_edge_id,
                                    sense: Sense::Reversed,
                                },
                            ],
                        }];
                    }
                }
                let cone_apex = match body.surfaces.get(surface.0) {
                    Some(&SurfaceDef::Cone { apex, .. }) => Some(apex),
                    _ => None,
                };
                let mut pending_cone_apex_vertex: Option<EntityId> = None;
                if let Some(apex) = cone_apex
                    && saw_vertex_loop
                    && loops.len() == 1
                    && loops[0].coedges.len() == 1
                {
                    let has_apex_line = loops[0].coedges.iter().any(|c| {
                        body.edge(c.edge).is_some_and(|e| {
                            matches!(body.curve(e.curve), Some(CurveDef::Line { .. }))
                                && e.vertices.iter().any(|vid| {
                                    body.vertex(*vid)
                                        .is_some_and(|v| v.point.distance(apex) <= 1e-3)
                                })
                        })
                    });
                    if !has_apex_line {
                        pending_cone_apex_vertex = vertex_loop_refs
                            .iter()
                            .filter_map(|v_ref| vertex_ids.get(v_ref).copied())
                            .find(|vid| {
                                body.vertex(*vid)
                                    .is_some_and(|v| v.point.distance(apex) <= 1e-3)
                            });
                    }
                }
                let same_sense = if flip_shell {
                    !face.same_sense
                } else {
                    face.same_sense
                };
                let id = builder.id();
                if let Some(v_apex_id) = pending_cone_apex_vertex {
                    cone_apex_splits.push((faces.len(), v_apex_id));
                }
                faces.push(Face {
                    domain: parameters::face_domain(&body, surface, &loops, same_sense),
                    id,
                    surface,
                    sense: if same_sense {
                        Sense::Forward
                    } else {
                        Sense::Reversed
                    },
                    loops,
                    tolerance: Tolerance::default(),
                });
            }
            for (cone_face_idx, v_apex_id) in cone_apex_splits {
                let Some(cone_face) = faces.get(cone_face_idx).cloned() else {
                    continue;
                };
                if cone_face.loops.len() != 1 || cone_face.loops[0].coedges.len() != 1 {
                    continue;
                }
                let rim_coedge = &cone_face.loops[0].coedges[0];
                let orig_edge_id = rim_coedge.edge;
                let orig_sense = rim_coedge.sense;
                let Some(orig_edge) = body.edge(orig_edge_id).cloned() else {
                    continue;
                };
                if orig_edge.vertices[0] != orig_edge.vertices[1] {
                    continue;
                }
                let v0_id = orig_edge.vertices[0];
                let Some(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                }) = body.curve(orig_edge.curve).cloned()
                else {
                    continue;
                };
                if (span.abs() - std::f64::consts::TAU).abs() > 1e-6 {
                    continue;
                }
                let (Some(v0_pt), Some(v_apex_pt)) = (
                    body.vertex(v0_id).map(|v| v.point),
                    body.vertex(v_apex_id).map(|v| v.point),
                ) else {
                    continue;
                };
                let full_circle = CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span,
                };
                let v1_pt = full_circle.point_at(0.5);
                let v1_id = builder.id();
                body.vertices.push(Vertex {
                    id: v1_id,
                    point: v1_pt,
                    tolerance: Tolerance::default(),
                });
                let c1_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start,
                    span: span * 0.5,
                });
                let c2_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Circle {
                    centre,
                    normal,
                    radius,
                    start: start + span * 0.5,
                    span: span * 0.5,
                });
                let e1_id = builder.id();
                body.edges.push(Edge {
                    id: e1_id,
                    curve: c1_ref,
                    vertices: [v0_id, v1_id],
                    tolerance: orig_edge.tolerance,
                });
                let e2_id = builder.id();
                body.edges.push(Edge {
                    id: e2_id,
                    curve: c2_ref,
                    vertices: [v1_id, v0_id],
                    tolerance: orig_edge.tolerance,
                });
                let delta0 = v_apex_pt - v0_pt;
                let delta1 = v_apex_pt - v1_pt;
                let (Some(dir0), Some(dir1)) = (delta0.normalized(), delta1.normalized()) else {
                    continue;
                };
                let g0_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Line {
                    origin: v0_pt,
                    direction: dir0,
                    length: delta0.length(),
                });
                let g1_ref = CurveRef(body.curves.len());
                body.curves.push(CurveDef::Line {
                    origin: v1_pt,
                    direction: dir1,
                    length: delta1.length(),
                });
                let e_g0_id = builder.id();
                body.edges.push(Edge {
                    id: e_g0_id,
                    curve: g0_ref,
                    vertices: [v0_id, v_apex_id],
                    tolerance: Tolerance::default(),
                });
                let e_g1_id = builder.id();
                body.edges.push(Edge {
                    id: e_g1_id,
                    curve: g1_ref,
                    vertices: [v1_id, v_apex_id],
                    tolerance: Tolerance::default(),
                });
                // Replace `orig_edge_id` on all sibling faces with `[e1, e2]`.
                for (idx, other_face) in faces.iter_mut().enumerate() {
                    if idx == cone_face_idx {
                        continue;
                    }
                    for loop_ in &mut other_face.loops {
                        let mut updated = Vec::with_capacity(loop_.coedges.len() + 1);
                        for c in &loop_.coedges {
                            if c.edge == orig_edge_id {
                                match c.sense {
                                    Sense::Forward => {
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e1_id,
                                            sense: Sense::Forward,
                                        });
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e2_id,
                                            sense: Sense::Forward,
                                        });
                                    }
                                    Sense::Reversed => {
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e2_id,
                                            sense: Sense::Reversed,
                                        });
                                        updated.push(Coedge {
                                            pcurve: None,
                                            edge: e1_id,
                                            sense: Sense::Reversed,
                                        });
                                    }
                                }
                            } else {
                                updated.push(c.clone());
                            }
                        }
                        loop_.coedges = updated;
                    }
                }
                let (loop1, loop2) = match orig_sense {
                    Sense::Forward => (
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Reversed,
                            },
                        ],
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e2_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Reversed,
                            },
                        ],
                    ),
                    Sense::Reversed => (
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e1_id,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Reversed,
                            },
                        ],
                        vec![
                            Coedge {
                                pcurve: None,
                                edge: e2_id,
                                sense: Sense::Reversed,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g1_id,
                                sense: Sense::Forward,
                            },
                            Coedge {
                                pcurve: None,
                                edge: e_g0_id,
                                sense: Sense::Reversed,
                            },
                        ],
                    ),
                };
                faces[cone_face_idx].loops = vec![Loop {
                    internal: false,
                    split: None,
                    coedges: loop1,
                }];
                faces.push(Face {
                    domain: None,
                    id: builder.id(),
                    surface: cone_face.surface,
                    sense: cone_face.sense,
                    loops: vec![Loop {
                        internal: false,
                        split: None,
                        coedges: loop2,
                    }],
                    tolerance: cone_face.tolerance,
                });
                body.edges.retain(|e| e.id != orig_edge_id);
            }
            body.shells.push(Shell {
                faces,
                boundary: boundaries.get(shell_ref).copied(),
            });
        }
        for (face_id, sib_face_id) in cadio_kernel::heal::heal_inverted_inner_loops(&mut body) {
            import_warnings.push(format!(
                "reversed inverted inner hole loop on face {face_id} and its adjacent rim on face {sib_face_id} to restore manifold winding"
            ));
        }
        if body.shells.is_empty() {
            return Err(StepError::Unsupported(
                "the file holds no MANIFOLD_SOLID_BREP, so it states no solid".to_owned(),
            ));
        }
        widen_import_tolerances(&mut body, bounded_tol, &mut import_warnings);
        body.tolerance = self
            .stated_tolerance
            .map(|tol| {
                let doc_unit = self.unit.unwrap_or(Unit::Millimetre);
                if doc_unit == unit {
                    tol
                } else {
                    let ratio = millimetres_per(doc_unit) / millimetres_per(unit);
                    Tolerance::stated(
                        tol.linear() * ratio,
                        tol.angular(),
                        tol.resolution() * ratio,
                    )
                    .unwrap_or(tol)
                }
            })
            .unwrap_or_else(|| Tolerance::for_scale(2.0 * body.extent()));
        Ok((body, import_warnings))
    }

    pub(super) fn build_tessellated_unchecked_with_warnings(
        &self,
        unit: Unit,
    ) -> Result<(Body, Vec<String>), StepError> {
        let scale = millimetres_per(unit) / self.length_unit()?;
        let mut import_warnings = Vec::new();
        let mut builder = Builder::new();
        let mut body = Body {
            kind: BodyKind::Solid,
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

        let mut vertex_ids: BTreeMap<(u64, usize), EntityId> = BTreeMap::new();
        let mut edge_ids: BTreeMap<(EntityId, EntityId), EntityId> = BTreeMap::new();
        let mut faces = Vec::new();
        let mut skipped_degenerate = 0usize;

        for &solid_ref in &self.tessellated_solid_ids {
            let Some(face_refs) = self.tessellated_solids.get(&solid_ref) else {
                continue;
            };
            for &face_ref in face_refs {
                let Some(tface) = self.tessellated_faces.get(&face_ref) else {
                    return Err(Self::missing(face_ref, "tessellated face"));
                };
                let Some(coords) = self.coordinates_lists.get(&tface.coords_ref) else {
                    return Err(Self::missing(tface.coords_ref, "COORDINATES_LIST"));
                };
                let resolve_idx = |local_1based: usize| -> Option<usize> {
                    if local_1based == 0 {
                        return None;
                    }
                    if tface.pnindex.is_empty() {
                        Some(local_1based - 1)
                    } else {
                        tface
                            .pnindex
                            .get(local_1based - 1)
                            .and_then(|&global_1based| global_1based.checked_sub(1))
                    }
                };
                for &[i0, i1, i2] in &tface.triangles {
                    let (Some(g0), Some(g1), Some(g2)) =
                        (resolve_idx(i0), resolve_idx(i1), resolve_idx(i2))
                    else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    if g0 == g1 || g1 == g2 || g0 == g2 {
                        skipped_degenerate += 1;
                        continue;
                    }
                    let (Some(&raw0), Some(&raw1), Some(&raw2)) =
                        (coords.get(g0), coords.get(g1), coords.get(g2))
                    else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    let p0 = Point3::new(raw0.x / scale, raw0.y / scale, raw0.z / scale);
                    let p1 = Point3::new(raw1.x / scale, raw1.y / scale, raw1.z / scale);
                    let p2 = Point3::new(raw2.x / scale, raw2.y / scale, raw2.z / scale);
                    let Some(normal) = (p1 - p0).cross(p2 - p0).normalized() else {
                        skipped_degenerate += 1;
                        continue;
                    };
                    let get_vertex = |g: usize,
                                      pt: Point3,
                                      builder: &mut Builder,
                                      vertices: &mut Vec<Vertex>,
                                      vertex_ids: &mut BTreeMap<(u64, usize), EntityId>|
                     -> EntityId {
                        if let Some(&id) = vertex_ids.get(&(tface.coords_ref, g)) {
                            return id;
                        }
                        let id = builder.id();
                        vertices.push(Vertex {
                            id,
                            point: pt,
                            tolerance: Tolerance::default(),
                        });
                        vertex_ids.insert((tface.coords_ref, g), id);
                        id
                    };
                    let v0 = get_vertex(g0, p0, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let v1 = get_vertex(g1, p1, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let v2 = get_vertex(g2, p2, &mut builder, &mut body.vertices, &mut vertex_ids);
                    let mut coedges = Vec::with_capacity(3);
                    let pairs = [(v0, p0, v1, p1), (v1, p1, v2, p2), (v2, p2, v0, p0)];
                    let mut degenerate_edge = false;
                    for (va, pa, vb, pb) in pairs {
                        let (lo_v, lo_p, hi_v, hi_p, sense) = if va <= vb {
                            (va, pa, vb, pb, Sense::Forward)
                        } else {
                            (vb, pb, va, pa, Sense::Reversed)
                        };
                        let eid = if let Some(&existing) = edge_ids.get(&(lo_v, hi_v)) {
                            existing
                        } else {
                            let Some(dir) = (hi_p - lo_p).normalized() else {
                                degenerate_edge = true;
                                break;
                            };
                            let curve_ref = CurveRef(body.curves.len());
                            body.curves.push(CurveDef::Line {
                                origin: lo_p,
                                direction: dir,
                                length: lo_p.distance(hi_p),
                            });
                            let eid = builder.id();
                            body.edges.push(Edge {
                                id: eid,
                                curve: curve_ref,
                                vertices: [lo_v, hi_v],
                                tolerance: Tolerance::default(),
                            });
                            edge_ids.insert((lo_v, hi_v), eid);
                            eid
                        };
                        coedges.push(Coedge {
                            pcurve: None,
                            edge: eid,
                            sense,
                        });
                    }
                    if degenerate_edge {
                        skipped_degenerate += 1;
                        continue;
                    }
                    let surf_ref = SurfaceRef(body.surfaces.len());
                    body.surfaces.push(SurfaceDef::Plane { origin: p0, normal });
                    faces.push(Face {
                        domain: None,
                        id: builder.id(),
                        surface: surf_ref,
                        sense: Sense::Forward,
                        loops: vec![Loop {
                            internal: false,
                            split: None,
                            coedges,
                        }],
                        tolerance: Tolerance::default(),
                    });
                }
            }
        }
        if faces.is_empty() {
            return Err(StepError::Unsupported(
                "TESSELLATED_SOLID contains no valid triangles".to_owned(),
            ));
        }
        if skipped_degenerate > 0 {
            import_warnings.push(format!(
                "AP242 tessellation: skipped {skipped_degenerate} degenerate triangles"
            ));
        }
        body.shells.push(Shell::new(faces));
        body.tolerance = Tolerance::for_scale(2.0 * body.extent());
        cadio_kernel::pcurve::fill_pcurves(&mut body);
        Ok((body, import_warnings))
    }

    pub(super) fn primary_part_name(&self) -> Option<String> {
        for (name, arguments) in self.records.values() {
            if name == "PRODUCT"
                && let Ok(items) = named(arguments, 1)
            {
                let label = product::label(items[0]);
                if !label.is_empty() {
                    return Some(label);
                }
            }
        }
        None
    }

    pub(super) fn resolve_surface_style_usage_color(&self, usage_ref: u64) -> Option<[f64; 3]> {
        let side_ref = self.surface_style_usages.get(&usage_ref)?;
        let fill_refs = self.surface_side_styles.get(side_ref)?;
        for fill_ref in fill_refs {
            if let Some(&style_ref) = self.surface_style_fill_areas.get(fill_ref)
                && let Some(color_refs) = self.fill_area_styles.get(&style_ref)
            {
                for color_ref in color_refs {
                    if let Some(&rgb_ref) = self.fill_area_style_colours.get(color_ref)
                        && let Some(&rgb) = self.colors.get(&rgb_ref)
                    {
                        return Some(rgb);
                    }
                }
            }
        }
        None
    }

    pub(super) fn resolve_style_color(&self, style_assignment: u64) -> Option<[f64; 3]> {
        if let Some(usages) = self.presentation_style_assignments.get(&style_assignment) {
            for &usage_ref in usages {
                if let Some(rgb) = self.resolve_surface_style_usage_color(usage_ref) {
                    return Some(rgb);
                }
            }
        }
        self.resolve_surface_style_usage_color(style_assignment)
    }

    pub(super) fn primary_color_rgb(&self) -> Option<[f64; 3]> {
        for (styles, _) in &self.styled_items {
            for &style_id in styles {
                if let Some(rgb) = self.resolve_style_color(style_id) {
                    return Some(rgb);
                }
            }
        }
        self.colors.values().next().copied()
    }
}

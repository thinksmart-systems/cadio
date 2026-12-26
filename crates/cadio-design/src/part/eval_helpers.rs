//! Dependency tracking and complex feature evaluation helpers on [`super::Part`].

use super::resolve::*;
use super::*;

impl Part {
    pub(super) fn datum_parents(
        &self,
        feature: &Feature,
        datum_keys: &BTreeMap<String, u64>,
    ) -> Vec<u64> {
        let mut keys = Vec::new();
        let mut push_name = |name: &str| {
            if let Some(&k) = datum_keys
                .get(name)
                .or_else(|| datum_keys.get(&self.resolve(name)))
            {
                keys.push(k);
            }
        };
        match feature.command.as_str() {
            DATUM_PLANE => {
                if let Ok(params) =
                    serde_json::from_value::<DatumPlaneParams>(feature.params.clone())
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_name(plane);
                }
            }
            DATUM_AXIS => {
                if let Ok(params) =
                    serde_json::from_value::<DatumAxisParams>(feature.params.clone())
                    && let Some(axis) = params.axis.as_deref()
                {
                    push_name(axis);
                }
            }
            _ => {}
        }
        keys
    }

    /// The keys of the bodies, profiles, datums, and 3D sketches this feature reads.
    pub(super) fn parents(
        &self,
        feature: &Feature,
        built: &BTreeMap<String, (Body, u64)>,
        datum_keys: &BTreeMap<String, u64>,
        profile_keys: &BTreeMap<String, u64>,
        sketch3d_keys: &BTreeMap<String, u64>,
    ) -> Result<Vec<u64>, crate::rules::Refusal> {
        let mut keys = Vec::new();
        let mut body_names: Vec<String> = Vec::new();
        let push_datum = |name: &str, keys: &mut Vec<u64>| {
            if let Some(&k) = datum_keys
                .get(name)
                .or_else(|| datum_keys.get(&self.resolve(name)))
            {
                keys.push(k);
            }
        };
        let push_sketch3d = |name: &str, keys: &mut Vec<u64>| {
            if let Some(&k) = sketch3d_keys
                .get(&self.resolve(name))
                .or_else(|| sketch3d_keys.get(name))
            {
                keys.push(k);
            }
        };
        match feature.command.as_str() {
            CREATE_BODY => {
                if let Ok(params) =
                    serde_json::from_value::<CreateBodyParams>(feature.params.clone())
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_datum(plane, &mut keys);
                }
            }
            CREATE_PROFILE => {
                let params: CreateProfileParams = serde_json::from_value(feature.params.clone())
                    .map_err(|e| self.refusal("params", feature, e.to_string()))?;
                if let Some(plane) = params.plane.as_deref() {
                    push_datum(plane, &mut keys);
                }
                body_names.extend(params.projections.into_iter().map(|p| p.entity));
            }
            CREATE_SLOT => {
                if let Ok(params) = SlotParams::from_json(&feature.params)
                    && let Some(plane) = params.plane.as_deref()
                {
                    push_datum(plane, &mut keys);
                }
            }
            CUT => {
                let p: CutBodiesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|e| self.refusal("params", feature, e.to_string()))?;
                body_names.extend([p.target, p.tool]);
            }
            BOOLEAN => {
                let params: BooleanParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.a);
                body_names.push(params.b);
                body_names.extend(params.tools);
            }
            PARTITION => {
                let params: PartitionParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.extend(params.bodies);
            }
            cadio_model::commands::SHEET_EDGE_FLANGE => {
                let params: cadio_model::commands::SheetEdgeFlangeParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            cadio_model::commands::SHEET_CORNER_RELIEF => {
                let params: cadio_model::commands::SheetCornerReliefParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            cadio_model::commands::MOLD_SHRINKAGE | cadio_model::commands::MOLD_SPLIT => {
                if let Some(id) = feature.params.get("id").and_then(Value::as_str) {
                    body_names.push(id.to_owned());
                }
            }
            cadio_model::commands::CREATE_PIPE_ROUTE
            | cadio_model::commands::CREATE_WIRE_HARNESS
            | cadio_model::commands::ADD_ROUTING_FITTING => {
                if let Some(sk) = feature.params.get("sketch_3d").and_then(Value::as_str) {
                    push_sketch3d(sk, &mut keys);
                }
            }
            FILLET => {
                let params: FilletParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            CHAMFER => {
                let params: ChamferParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            FILLET_VARIABLE | FILLET_TRITANGENT | FILLET_FACE_TO_FACE | FILLET_VERTEX_SETBACK => {
                if let Some(id) = feature.params.get("id").and_then(Value::as_str) {
                    body_names.push(id.to_owned());
                }
            }
            cadio_model::commands::FAIR_CURVE
            | cadio_model::commands::FAIR_SURFACE
            | cadio_model::commands::MATCH_SURFACE
            | cadio_model::commands::NURBS_TO_SUBD => {
                if let Some(id) = feature.params.get("id").and_then(Value::as_str) {
                    body_names.push(id.to_owned());
                }
                if let Some(rid) = feature.params.get("reference_id").and_then(Value::as_str) {
                    body_names.push(rid.to_owned());
                }
            }
            DRAFT => {
                let params: DraftParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
                if let PlaneRef::Named(plane) = &params.neutral_plane {
                    push_datum(plane, &mut keys);
                }
                if let DirectionRef::Named(dir) = &params.pull_direction {
                    push_datum(dir, &mut keys);
                }
            }
            SWEEP => {
                let params: SweepParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                if let Some(target) = params.profile.as_deref().or(params.on.as_deref()) {
                    if let Some(&k) = profile_keys
                        .get(&self.resolve(target))
                        .or_else(|| profile_keys.get(target))
                    {
                        keys.push(k);
                    } else {
                        body_names.push(target.to_owned());
                    }
                }
                if let Some(PlaneRef::Named(plane)) = &params.plane {
                    push_datum(plane, &mut keys);
                }
                if let Some(sk) = feature.params.get("sketch_3d").and_then(Value::as_str) {
                    push_sketch3d(sk, &mut keys);
                }
            }
            LOFT => {
                let params: LoftParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                for section in &params.sections {
                    if let Some(feat) = &section.feature {
                        if let Some(&k) = profile_keys
                            .get(&self.resolve(feat))
                            .or_else(|| profile_keys.get(feat))
                        {
                            keys.push(k);
                        } else {
                            body_names.push(feat.clone());
                        }
                    }
                    if let Some(PlaneRef::Named(plane)) = &section.plane {
                        push_datum(plane, &mut keys);
                    }
                }
                if let Some(DirectionRef::Named(dir)) = &params.start_tangent {
                    push_datum(dir, &mut keys);
                }
                if let Some(DirectionRef::Named(dir)) = &params.end_tangent {
                    push_datum(dir, &mut keys);
                }
            }
            EXTRUDE_TO_LIMIT => {
                let params: ExtrudeToLimitParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Some(feat) = &params.profile {
                    if let Some(&k) = profile_keys
                        .get(&self.resolve(feat))
                        .or_else(|| profile_keys.get(feat))
                    {
                        keys.push(k);
                    } else {
                        body_names.push(feat.clone());
                    }
                }
                if let Some(target) = &params.target {
                    body_names.push(target.clone());
                }
                if let Some(PlaneRef::Named(plane)) = &params.plane {
                    push_datum(plane, &mut keys);
                }
                if let Some(sk) = feature.params.get("sketch_3d").and_then(Value::as_str) {
                    push_sketch3d(sk, &mut keys);
                }
            }
            cadio_model::commands::SHELL => {
                let params: ShellParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            OFFSET_FACES => {
                let params: OffsetFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            MOVE_FACES => {
                let params: MoveFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            REPLACE_FACE => {
                let params: ReplaceFaceParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            DELETE_FACES => {
                let params: DeleteFacesParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            DEFEATURE => {
                let params: DefeatureParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            HEAL => {
                let params: HealParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
            }
            CUT_HOLE => {
                let params = CutHoleParams::from_json(&feature.params).map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Some(id) = params.id {
                    body_names.push(id);
                }
            }
            PLACE | OCCURRENCE => {
                let (params, _) = PlaceParams::read(&feature.command, &feature.params)
                    .map_err(|error| self.refusal("params", feature, error))?;
                body_names.push(params.id);
            }
            MIRROR => {
                let params: MirrorParams =
                    serde_json::from_value(feature.params.clone()).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                body_names.push(params.id);
                if let Some(plane) = params.plane.as_deref() {
                    push_datum(plane, &mut keys);
                }
            }
            _ => {}
        }
        for name in &body_names {
            let key = built
                .get(&self.resolve(name))
                .map(|(_, key)| *key)
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{name}` is not a body `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?;
            keys.push(key);
        }
        Ok(keys)
    }

    pub(super) fn eval_fillet(
        &self,
        feature: &Feature,
        target: &Body,
        journal: Option<&cadio_model::TopologyJournal>,
        params: &FilletParams,
    ) -> Result<Body, crate::rules::Refusal> {
        if params.requires_general_blend() {
            let edges = if let Some(sel) = &params.selector {
                selectors::resolve_native_edge_selector(target, journal, sel)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            } else if params.edges.is_none()
                && params.edge_ids.is_none()
                && params.seed_edge.is_none()
            {
                let vertical = vertical_edges(target);
                if vertical.is_empty() {
                    return Err(self.refusal(
                        &feature.command,
                        feature,
                        "the body has no vertical edge to round".to_owned(),
                    ));
                }
                vertical
            } else {
                resolve_edge_list(
                    target,
                    params.edges.as_deref(),
                    params.edge_ids.as_deref(),
                    params.seed_edge,
                    params.tangent_chain,
                    params.angle_tolerance,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            };
            let result = if let Some(chordal_width) = params.chordal_width {
                cadio_kernel::blend::fillet_edges_chordal(
                    target,
                    &edges,
                    chordal_width,
                    Tolerance::default(),
                )
            } else if let Some(mode) = params.overflow_mode {
                let keep_edges = resolve_edge_list(
                    target,
                    params.keep_edges.as_deref(),
                    params.keep_edge_ids.as_deref(),
                    None,
                    false,
                    None,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let kernel_mode = match mode {
                    OverflowMode::TrimAtKeepEdge => {
                        cadio_kernel::blend::OverflowMode::TrimAtKeepEdge
                    }
                    OverflowMode::RollOverKeepEdge => {
                        cadio_kernel::blend::OverflowMode::RollOverKeepEdge
                    }
                };
                cadio_kernel::blend::fillet_edges_with_overflow(
                    target,
                    &edges,
                    &keep_edges,
                    params.radius,
                    kernel_mode,
                    Tolerance::default(),
                )
            } else if params.continuity == Some(BlendContinuityMode::G2) {
                cadio_kernel::blend::fillet_edges_g2(
                    target,
                    &edges,
                    params.radius,
                    Tolerance::default(),
                )
            } else {
                cadio_kernel::blend::fillet_edges(
                    target,
                    &edges,
                    params.radius,
                    Tolerance::default(),
                )
            };
            return result
                .map(|res| res.body)
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }

        let vertical = vertical_edges(target);
        if params.edges.is_none() || params.radius == 0.0 {
            let chosen: Vec<cadio_model::EntityId> = match &params.edges {
                Some(indices) => indices
                    .iter()
                    .filter_map(|index| vertical.get(*index).copied())
                    .collect(),
                None => vertical,
            };
            if chosen.is_empty() {
                return Err(self.refusal(
                    &feature.command,
                    feature,
                    "the body has no vertical edge to round".to_owned(),
                ));
            }
            return cadio_kernel::fillet::fillet_vertical_edges(target, &chosen, params.radius)
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }

        let indices = params.edges.as_deref().unwrap_or(&[]);
        if target.sweep.is_some() && indices.iter().all(|&idx| idx < vertical.len()) {
            let chosen_vertical: Vec<cadio_model::EntityId> = indices
                .iter()
                .filter_map(|index| vertical.get(*index).copied())
                .collect();
            match cadio_kernel::fillet::fillet_vertical_edges(
                target,
                &chosen_vertical,
                params.radius,
            ) {
                Ok(body) => return Ok(body),
                Err(cadio_kernel::KernelError::Unsupported { .. }) => {}
                Err(error) => {
                    return Err(self.refusal(&feature.command, feature, error.to_string()));
                }
            }
        }

        let edges = resolve_edge_list(target, Some(indices), None, None, false, None)
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        cadio_kernel::blend::fillet_edges(target, &edges, params.radius, Tolerance::default())
            .map(|res| res.body)
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    pub(super) fn eval_sweep(
        &self,
        feature: &Feature,
        params: &SweepParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        sketches_3d: &BTreeMap<String, cadio_model::Sketch3D>,
    ) -> Result<Body, crate::rules::Refusal> {
        let (profile, default_plane) = if let Some(source) = &params.source {
            profile_from_recipe(&source.command, &source.params, datum_planes, &self.name)
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?
        } else {
            let target_name = params
                .profile
                .as_deref()
                .or(params.on.as_deref())
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        "a sweep names the profile or outline it carries, and this one names none"
                            .to_owned(),
                    )
                })?;
            profiles
                .get(&self.resolve(target_name))
                .or_else(|| profiles.get(target_name))
                .cloned()
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{target_name}` is not a profile `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?
        };
        let scale = Unit::Millimetre
            .length_scale_from(params.unit.as_deref())
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let plane = match &params.plane {
            Some(plane_ref) => {
                resolve_plane_ref(datum_planes, plane_ref, params.unit.as_deref(), &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            }
            None => default_plane,
        };
        let twist_radians = params
            .twist_radians
            .or_else(|| params.twist_degrees.map(f64::to_radians))
            .unwrap_or(0.0);
        let options = cadio_kernel::loft::SweepOptions {
            twist_radians,
            end_scale: params.end_scale,
            twist_law: params.twist_law.clone(),
            scale_law: params.scale_law.clone(),
        };
        let has_non_trivial_law = !options.is_trivial();
        let sweep_curve = |curve: &cadio_model::CurveDef| -> Result<Body, crate::rules::Refusal> {
            if let Some(inner_radius) = params.inner_radius {
                let outer_radius = cadio_kernel::loft::circular_profile_radius(&profile)
                    .ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            "a hollow sweep (`inner_radius`) requires an origin-centered circular outer profile"
                                .to_owned(),
                        )
                    })?;
                cadio_kernel::loft::sweep_hollow_tube(
                    outer_radius,
                    inner_radius * scale,
                    curve,
                    options.clone(),
                    Tolerance::default(),
                )
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
            } else {
                cadio_kernel::loft::sweep_along_curve(
                    &profile,
                    curve,
                    options.clone(),
                    Tolerance::default(),
                )
                .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
            }
        };

        if let Some(sk_id) = &params.spine_sketch_3d {
            let sketch = sketches_3d
                .get(&self.resolve(sk_id))
                .or_else(|| sketches_3d.get(sk_id))
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!("unknown 3D sketch `{sk_id}` referenced by sweep"),
                    )
                })?;
            let spine =
                cadio_kernel::sketch3d_wire::lower_sketch3d_spine(sketch, Tolerance::default())
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
            let curve = scale_curve_def(&spine.composite, scale)
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            return sweep_curve(&curve);
        }

        if let Some(spine) = &params.spine {
            let curve = spine
                .to_curve_def()
                .and_then(|c| scale_curve_def(&c, scale))
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            return sweep_curve(&curve);
        }

        let Some(path) = &params.path else {
            return Err(self.refusal(
                &feature.command,
                feature,
                "a sweep needs a `path` or `spine` curve".to_owned(),
            ));
        };
        match path {
            SweepPath::Curve(curve) => {
                let curve = curve
                    .to_curve_def()
                    .and_then(|c| scale_curve_def(&c, scale))
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                sweep_curve(&curve)
            }
            SweepPath::Points(points) => {
                if points.len() == 2 {
                    let p0 = cadio_model::Point3::new(
                        points[0][0] * scale,
                        points[0][1] * scale,
                        points[0][2] * scale,
                    );
                    let p1 = cadio_model::Point3::new(
                        points[1][0] * scale,
                        points[1][1] * scale,
                        points[1][2] * scale,
                    );
                    let curve = cadio_model::CurveDef::line(p0, p1);
                    sweep_curve(&curve)
                } else {
                    if params.inner_radius.is_some() {
                        return Err(self.refusal(
                            &feature.command,
                            feature,
                            "a hollow sweep (`inner_radius`) requires a 2-point line or analytic/NURBS spine curve"
                                .to_owned(),
                        ));
                    }
                    if has_non_trivial_law {
                        return Err(self.refusal(
                            &feature.command,
                            feature,
                            "twist, end_scale, and sweep laws require a 2-point line or analytic/NURBS spine curve"
                                .to_owned(),
                        ));
                    }
                    let pts: Vec<cadio_model::Point3> = points
                        .iter()
                        .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
                        .collect();
                    cadio_kernel::sweep::sweep_along(
                        &profile,
                        &pts,
                        plane.normal,
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
                }
            }
            SweepPath::Text(text) => {
                if params.inner_radius.is_some() {
                    return Err(self.refusal(
                        &feature.command,
                        feature,
                        "a hollow sweep (`inner_radius`) requires a 2-point line or analytic/NURBS spine curve"
                            .to_owned(),
                    ));
                }
                if has_non_trivial_law {
                    return Err(self.refusal(
                        &feature.command,
                        feature,
                        "twist, end_scale, and sweep laws require a 3D spine curve".to_owned(),
                    ));
                }
                let pts = parse_sweep_text_path(text, &plane, scale)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                cadio_kernel::sweep::sweep_along(&profile, &pts, plane.normal, Tolerance::default())
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
            }
        }
    }

    pub(super) fn eval_loft(
        &self,
        feature: &Feature,
        params: &LoftParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        datum_axes: &BTreeMap<String, ([f64; 3], [f64; 3])>,
    ) -> Result<Body, crate::rules::Refusal> {
        let mut sections = Vec::with_capacity(params.sections.len());
        for spec in &params.sections {
            let scale = Unit::Millimetre
                .length_scale_from(spec.unit.as_deref())
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            let (profile, default_plane) = if let Some(feat) = &spec.feature {
                profiles
                    .get(&self.resolve(feat))
                    .or_else(|| profiles.get(feat))
                    .cloned()
                    .ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{feat}` is not a profile `{}` built before `{}`",
                                self.name,
                                feature.id.qualified()
                            ),
                        )
                    })?
            } else if let Some(points) = &spec.points {
                let profile = build_profile_from_outline(points, &spec.arcs, &spec.holes)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                (profile, cadio_model::Plane::xy())
            } else {
                return Err(self.refusal(
                    &feature.command,
                    feature,
                    "loft section must specify either `feature` or inline `points`".to_owned(),
                ));
            };
            let base_plane = match &spec.plane {
                Some(plane_ref) => {
                    resolve_plane_ref(datum_planes, plane_ref, spec.unit.as_deref(), &self.name)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                None => default_plane,
            };
            let plane = cadio_model::Plane {
                origin: base_plane.origin + base_plane.normal * (spec.at * scale),
                ..base_plane
            };
            sections.push(cadio_kernel::loft::LoftSection::new(profile, plane));
        }
        if !params.guides.is_empty() {
            let mut guides = Vec::with_capacity(params.guides.len());
            for guide in &params.guides {
                guides.push(
                    guide
                        .to_curve_def()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?,
                );
            }
            let first = sections[0].plane.origin;
            let last = sections[sections.len() - 1].plane.origin;
            let spine = cadio_model::CurveDef::line(first, last);
            return cadio_kernel::sweep::sweep_with_guides(
                &sections[0].profile,
                &spine,
                &guides,
                Tolerance::default(),
            )
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()));
        }
        let start_tangent = params
            .start_tangent
            .as_ref()
            .map(|d| resolve_direction_ref(datum_axes, datum_planes, d, &self.name))
            .transpose()
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let end_tangent = params
            .end_tangent
            .as_ref()
            .map(|d| resolve_direction_ref(datum_axes, datum_planes, d, &self.name))
            .transpose()
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let options = cadio_kernel::loft::LoftOptions {
            start_tangent,
            end_tangent,
            start_magnitude: params.start_magnitude,
            end_magnitude: params.end_magnitude,
            guides: Vec::new(),
        };
        cadio_kernel::loft::loft_sections_with_options(&sections, options, Tolerance::default())
            .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }

    pub(super) fn eval_extrude_to_limit(
        &self,
        feature: &Feature,
        params: &ExtrudeToLimitParams,
        profiles: &BTreeMap<String, (Profile, cadio_model::Plane)>,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
        built: &BTreeMap<String, (Body, u64)>,
    ) -> Result<Body, crate::rules::Refusal> {
        let scale = Unit::Millimetre
            .length_scale_from(params.unit.as_deref())
            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
        let (profile, default_plane) = if let Some(feat) = &params.profile {
            profiles
                .get(&self.resolve(feat))
                .or_else(|| profiles.get(feat))
                .cloned()
                .ok_or_else(|| {
                    self.refusal(
                        &feature.command,
                        feature,
                        format!(
                            "`{feat}` is not a profile `{}` built before `{}`",
                            self.name,
                            feature.id.qualified()
                        ),
                    )
                })?
        } else if let Some(points) = &params.points {
            let profile = build_profile_from_outline(points, &params.arcs, &params.holes)
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
            (profile, cadio_model::Plane::xy())
        } else {
            return Err(self.refusal(
                &feature.command,
                feature,
                "extrude_to_limit must specify either `profile` or inline `points`".to_owned(),
            ));
        };
        let base_plane = match &params.plane {
            Some(plane_ref) => {
                resolve_plane_ref(datum_planes, plane_ref, params.unit.as_deref(), &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?
            }
            None => default_plane,
        };
        let plane = cadio_model::Plane {
            origin: base_plane.origin + base_plane.normal * (params.at * scale),
            ..base_plane
        };
        let target = match &params.target {
            Some(target_id) => Some(self.built_body(built, feature, target_id)?),
            None => None,
        };
        let kernel_kind = match params.limit {
            LimitKind::Offset => cadio_kernel::LimitKind::OffsetFromProfile,
            LimitKind::Next => cadio_kernel::LimitKind::NextAlongAxis,
            LimitKind::ThroughAll => cadio_kernel::LimitKind::ThroughNextAlongAxis,
            LimitKind::Last => cadio_kernel::LimitKind::LastAlongAxis,
            LimitKind::UntilGeometry => cadio_kernel::LimitKind::UntilGeometry,
        };
        let thickness = params.thickness * scale;
        let primary = cadio_kernel::Limit {
            kind: kernel_kind,
            offset: params.offset * scale,
            reversed: false,
            thickness,
        };
        let secondary = cadio_kernel::Limit {
            kind: cadio_kernel::LimitKind::OffsetFromProfile,
            offset: params.below * scale,
            reversed: false,
            thickness,
        };
        let (limit_a, limit_b) = if params.reversed {
            (primary, secondary)
        } else {
            (secondary, primary)
        };
        cadio_kernel::extrude::extrude_to_limit(
            &profile,
            plane,
            limit_a,
            limit_b,
            target,
            Tolerance::default(),
        )
        .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))
    }
}

//! Part feature evaluation (`Part::body_with`) and body lookup helpers.

use super::resolve::*;
use super::*;

impl Part {
    /// The body, and how much of it this run had to build.
    ///
    /// With a cache, a feature whose command, parameters and consumed bodies are unchanged is
    /// answered from what it built last time; a feature whose input changed misses and is built
    /// again, and every feature downstream of it misses too, because its key carries theirs.
    #[cfg(feature = "std-fs")]
    pub fn body_with(
        &self,
        cache: Option<&crate::cache::Cache>,
    ) -> Result<crate::cache::Build, crate::rules::Refusal> {
        self.eval_features(cache)
    }

    pub(crate) fn eval_features(
        &self,
        #[cfg(feature = "std-fs")] cache: Option<&crate::cache::Cache>,
    ) -> Result<crate::cache::Build, crate::rules::Refusal> {
        let mut resolved_features = self.features.clone();
        if !self.parameters.is_empty() || !self.bindings.is_empty() {
            let mut doc = self.raw_program(Unit::Millimetre);
            if let Err(err) = doc.resolve_bindings() {
                return Err(crate::rules::Refusal {
                    capability: "parameters".to_owned(),
                    entity: self.name.clone(),
                    reason: err.to_string(),
                    at: None,
                });
            }
            for (feature, record) in resolved_features.iter_mut().zip(doc.program.iter()) {
                feature.params = record.params.clone();
            }
        }
        let mut built: BTreeMap<String, (Body, u64)> = BTreeMap::new();
        let mut lineage = selectors::NativeLineage::default();
        // Absolute placements read the definition in local coordinates, including on cache hits.
        let mut instances = instance::Instances::default();
        let mut datum_planes: BTreeMap<String, cadio_model::Plane> = BTreeMap::new();
        let mut datum_axes: BTreeMap<String, ([f64; 3], [f64; 3])> = BTreeMap::new();
        let mut datum_keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut profiles: BTreeMap<String, (Profile, cadio_model::Plane)> = BTreeMap::new();
        let mut profile_keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut sketches_3d: BTreeMap<String, cadio_model::Sketch3D> = BTreeMap::new();
        let mut sketch3d_keys: BTreeMap<String, u64> = BTreeMap::new();
        let mut sheet_metals: BTreeMap<String, cadio_model::SheetMetalModel> = BTreeMap::new();
        let mut current: Option<Body> = None;
        #[cfg_attr(not(feature = "std-fs"), allow(unused_mut))]
        let mut reused = 0usize;
        let mut rebuilt = 0usize;
        for feature in &resolved_features {
            if feature.command.as_str() == SET_CONSTRAINTS {
                let params = SetConstraintsParams::from_json(&feature.params).map_err(|error| {
                    self.refusal(
                        "params",
                        feature,
                        format!("`{}`: {error}", feature.id.qualified()),
                    )
                })?;
                if let Err(reason) =
                    validate_constraints(&feature.id.qualified(), &params.constraints)
                {
                    return Err(self.refusal(SET_CONSTRAINTS, feature, reason));
                }
                continue;
            }
            if matches!(
                feature.command.as_str(),
                cadio_model::commands::DIMENSION
                    | cadio_model::commands::ADD_DATUM_FEATURE
                    | cadio_model::commands::ADD_FCF
                    | SET_HIDDEN
            ) {
                continue;
            }
            if feature.command.as_str() == cadio_model::commands::GENERATE_TOOLPATH {
                cadio_model::commands::validate_record(
                    cadio_model::commands::GENERATE_TOOLPATH,
                    &feature.params,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                continue;
            }
            if matches!(
                feature.command.as_str(),
                cadio_model::commands::CREATE_SKETCH_3D
                    | cadio_model::commands::SKETCH3D_ADD_LINE
                    | cadio_model::commands::SKETCH3D_ADD_ARC
                    | cadio_model::commands::SKETCH3D_ADD_SPLINE
                    | cadio_model::commands::SKETCH3D_CONSTRAIN
            ) {
                let rec_id = feature.id.qualified();
                crate::sketch3d::apply_sketch3d_command(
                    &mut sketches_3d,
                    &datum_planes,
                    &self.name,
                    &feature.command,
                    &rec_id,
                    &feature.params,
                )
                .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let target_sk =
                    if feature.command.as_str() == cadio_model::commands::CREATE_SKETCH_3D {
                        rec_id.clone()
                    } else {
                        feature
                            .params
                            .get("id")
                            .and_then(Value::as_str)
                            .map(|s| self.resolve(s))
                            .unwrap_or_else(|| rec_id.clone())
                    };
                let mut sk_parents: Vec<u64> = Vec::new();
                if let Some(&prev) = sketch3d_keys.get(&target_sk) {
                    sk_parents.push(prev);
                }
                if let Some(constraints) =
                    feature.params.get("constraints").and_then(Value::as_array)
                {
                    for c in constraints {
                        if let Some(plane) = c.get("plane").and_then(Value::as_str)
                            && let Some(&dk) = datum_keys
                                .get(plane)
                                .or_else(|| datum_keys.get(&self.resolve(plane)))
                        {
                            sk_parents.push(dk);
                        }
                    }
                }
                let sk_key = crate::cache::key(
                    cadio_kernel::VERSION,
                    &sk_parents,
                    &feature.command,
                    &feature.params,
                );
                sketch3d_keys.insert(target_sk, sk_key);
                if feature.command.as_str() == cadio_model::commands::CREATE_SKETCH_3D
                    && let Some(name) = feature.params.get("name").and_then(Value::as_str)
                {
                    sketch3d_keys.insert(name.to_owned(), sk_key);
                }
                continue;
            }
            if feature.command.as_str() == DATUM_PLANE {
                cadio_model::commands::validate_record(DATUM_PLANE, &feature.params)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let params: DatumPlaneParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                let plane = resolve_datum_plane(&datum_planes, &params, &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let parent_keys = self.datum_parents(feature, &datum_keys);
                let key = crate::cache::key(
                    cadio_kernel::VERSION,
                    &parent_keys,
                    &feature.command,
                    &feature.params,
                );
                register_datum_plane(
                    &mut datum_planes,
                    &mut datum_keys,
                    feature,
                    params.name.as_deref(),
                    plane,
                    key,
                );
                continue;
            }
            if feature.command.as_str() == DATUM_AXIS {
                cadio_model::commands::validate_record(DATUM_AXIS, &feature.params)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let params: DatumAxisParams = serde_json::from_value(feature.params.clone())
                    .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                let axis = resolve_datum_axis(&datum_axes, &datum_planes, &params, &self.name)
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                let parent_keys = self.datum_parents(feature, &datum_keys);
                let key = crate::cache::key(
                    cadio_kernel::VERSION,
                    &parent_keys,
                    &feature.command,
                    &feature.params,
                );
                register_datum_axis(
                    &mut datum_axes,
                    &mut datum_keys,
                    feature,
                    params.name.as_deref(),
                    axis,
                    key,
                );
                continue;
            }
            let identity = feature.id.qualified();
            if let Some(neighbour) = &feature.beside {
                self.built_body(&built, feature, neighbour)?;
            }
            let placement = if matches!(feature.command.as_str(), PLACE | OCCURRENCE) {
                let (params, _) = PlaceParams::read(&feature.command, &feature.params)
                    .map_err(|error| self.refusal("params", feature, error))?;
                let target = self.built_body(&built, feature, &params.id)?;
                Some(instances.place(feature, self.resolve(&params.id), target, params))
            } else {
                if let Some(target) = &feature.target {
                    instances.begin_edit(&self.resolve(target), &mut built);
                }
                None
            };
            let key = crate::cache::key(
                cadio_kernel::VERSION,
                &self.parents(feature, &built, &datum_keys, &profile_keys, &sketch3d_keys)?,
                &feature.command,
                &feature.params,
            );
            // Profiles also feed later operations when the solid is a cache hit.
            let section = match feature.command.as_str() {
                CREATE_PROFILE => Some(self.evaluated_outline(feature, &datum_planes, &built)?),
                CREATE_BODY | CREATE_CYLINDER | CREATE_SLOT => profile_from_recipe(
                    &feature.command,
                    &feature.params,
                    &datum_planes,
                    &self.name,
                )
                .ok(),
                _ => None,
            };
            if let Some(section) = section {
                profiles.insert(identity.clone(), section);
                profile_keys.insert(identity.clone(), key);
            }
            // Sheet metal parametric models stay synchronized even on disk cache hits so
            // downstream edge flanges and corner reliefs always see the exact flange tree.
            let active_sheet_model = match feature.command.as_str() {
                cadio_model::commands::SHEET_BASE_FLANGE => {
                    cadio_model::commands::validate_record(
                        cadio_model::commands::SHEET_BASE_FLANGE,
                        &feature.params,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: cadio_model::commands::SheetBaseFlangeParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let model = params
                        .to_model()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    sheet_metals.insert(identity.clone(), model.clone());
                    Some(model)
                }
                cadio_model::commands::SHEET_EDGE_FLANGE => {
                    cadio_model::commands::validate_record(
                        cadio_model::commands::SHEET_EDGE_FLANGE,
                        &feature.params,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: cadio_model::commands::SheetEdgeFlangeParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target_key = self.resolve(&params.id);
                    let model = sheet_metals.get_mut(&target_key).ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{}` is not a sheet metal feature `{}` built before `{}`",
                                params.id,
                                self.name,
                                feature.id.qualified()
                            ),
                        )
                    })?;
                    crate::sheet_metal::apply_edge_flange_to_model(model, &params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    Some(model.clone())
                }
                cadio_model::commands::SHEET_CORNER_RELIEF => {
                    cadio_model::commands::validate_record(
                        cadio_model::commands::SHEET_CORNER_RELIEF,
                        &feature.params,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: cadio_model::commands::SheetCornerReliefParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target_key = self.resolve(&params.id);
                    let model = sheet_metals.get_mut(&target_key).ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{}` is not a sheet metal feature `{}` built before `{}`",
                                params.id,
                                self.name,
                                feature.id.qualified()
                            ),
                        )
                    })?;
                    crate::sheet_metal::apply_corner_relief_to_model(model, &params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    Some(model.clone())
                }
                _ => None,
            };
            let mut record_built = |built: &mut BTreeMap<String, (Body, u64)>,
                                    lineage: &mut selectors::NativeLineage,
                                    current: &mut Option<Body>,
                                    mut body: Body| {
                let is_split = feature.command.as_str() == cadio_model::commands::MOLD_SPLIT;
                if !is_split {
                    lineage.record_feature(feature, &identity, built, &body);
                }
                if let Some(target) = &feature.target {
                    let target = self.resolve(target);
                    if feature.command != PLACE {
                        body = instances.refresh(&target, body, key, built);
                    }
                    built.insert(target, (body.clone(), key));
                }
                let key = if let Some(neighbour) = &feature.beside {
                    let previous = &built[neighbour].0;
                    let (placed, pose) = instances.adjacent(&identity, body, neighbour, previous);
                    body = placed;
                    crate::cache::key(cadio_kernel::VERSION, &[key], PLACE, &json!(pose.offset()))
                } else {
                    key
                };
                if !is_split {
                    built.insert(identity.clone(), (body.clone(), key));
                }
                *current = Some(body);
            };
            let is_mold_split = feature.command.as_str() == cadio_model::commands::MOLD_SPLIT;
            let split_core_key = crate::cache::key(
                cadio_kernel::VERSION,
                &[key],
                cadio_model::commands::MOLD_SPLIT,
                &json!("core"),
            );
            let split_cavity_key = crate::cache::key(
                cadio_kernel::VERSION,
                &[key],
                cadio_model::commands::MOLD_SPLIT,
                &json!("cavity"),
            );
            let split_core_id = if is_mold_split {
                feature
                    .params
                    .get("core_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            } else {
                None
            };
            let split_cavity_id = if is_mold_split {
                feature
                    .params
                    .get("cavity_id")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            } else {
                None
            };
            #[cfg(feature = "std-fs")]
            if is_mold_split {
                if let Some((core_body, cavity_body)) = cache.and_then(|c| {
                    let core = c.get(split_core_key)?;
                    let cavity = c.get(split_cavity_key)?;
                    Some((core, cavity))
                }) {
                    if let Some(cid) = &split_core_id {
                        built.insert(cid.clone(), (core_body, split_core_key));
                    }
                    if let Some(cid) = &split_cavity_id {
                        built.insert(cid.clone(), (cavity_body.clone(), split_cavity_key));
                    }
                    reused += 1;
                    record_built(&mut built, &mut lineage, &mut current, cavity_body);
                    continue;
                }
            } else if let Some(body) = cache.and_then(|cache| cache.get(key)) {
                reused += 1;
                record_built(&mut built, &mut lineage, &mut current, body);
                continue;
            }
            // Nobody else builds this key while this run does: a second process that missed the
            // same entry waits, then answers from what the first one wrote.
            #[cfg(feature = "std-fs")]
            let _guard = cache.map(|cache| cache.guard(key));
            #[cfg(feature = "std-fs")]
            if is_mold_split {
                if let Some((core_body, cavity_body)) = cache.and_then(|c| {
                    let core = c.get(split_core_key)?;
                    let cavity = c.get(split_cavity_key)?;
                    Some((core, cavity))
                }) {
                    if let Some(cid) = &split_core_id {
                        built.insert(cid.clone(), (core_body, split_core_key));
                    }
                    if let Some(cid) = &split_cavity_id {
                        built.insert(cid.clone(), (cavity_body.clone(), split_cavity_key));
                    }
                    reused += 1;
                    record_built(&mut built, &mut lineage, &mut current, cavity_body);
                    continue;
                }
            } else if let Some(body) = cache.and_then(|cache| cache.get(key)) {
                reused += 1;
                record_built(&mut built, &mut lineage, &mut current, body);
                continue;
            }
            let body = match feature.command.as_str() {
                CREATE_BODY => self.extrude_box(feature, &datum_planes)?,
                CREATE_PROFILE => {
                    let params: CreateProfileParams =
                        serde_json::from_value(feature.params.clone())
                            .map_err(|e| self.refusal("params", feature, e.to_string()))?;
                    let (profile, plane) = &profiles[&identity];
                    cadio_kernel::extrude_on(
                        profile,
                        *plane,
                        cadio_kernel::Limit::offset(params.below),
                        cadio_kernel::Limit::offset(params.above),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal("extrude", feature, error.to_string()))?
                }
                CREATE_CYLINDER => {
                    let params = CylinderParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    cadio_kernel::extrude(
                        &cadio_model::Profile::circle(params.radius),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                CREATE_COIL_SPRING => {
                    cadio_model::commands::validate_record(CREATE_COIL_SPRING, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: cadio_model::commands::CoilSpringParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let spec = crate::standard::springs::params_to_kernel_spec(&params);
                    cadio_kernel::spring::build_coil_spring(&spec, Tolerance::default()).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                TORUS => {
                    cadio_model::commands::validate_record(TORUS, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params = TorusParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    if let Some(inner_radius) = params.inner_radius {
                        cadio_kernel::torus_tube(
                            params.major_radius,
                            params.minor_radius,
                            inner_radius,
                            Tolerance::default(),
                        )
                    } else {
                        cadio_kernel::torus(
                            params.major_radius,
                            params.minor_radius,
                            Tolerance::default(),
                        )
                    }
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                CREATE_SLOT => {
                    let params = SlotParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let plane =
                        resolve_plane_word(&datum_planes, params.plane.as_deref(), &self.name)
                            .map_err(|reason| self.refusal("plane", feature, reason))?;
                    cadio_kernel::extrude_on(
                        &cadio_model::Profile::slot(params.length, params.width),
                        plane,
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        cadio_kernel::Limit::offset(params.height * 0.5),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                REVOLVE => {
                    let params = RevolveParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let axis = cadio_model::Axis::parse(&params.axis).ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!(
                                "`{}` is not an axis to revolve about; write x, y or z",
                                params.axis
                            ),
                        )
                    })?;
                    let top = if params.top > 0.0 {
                        params.top
                    } else if params.inner > 0.0 {
                        params.outer
                    } else {
                        0.0
                    };
                    cadio_kernel::revolve::revolve_angle(
                        &cadio_kernel::revolve::ring_profile(
                            params.inner,
                            params.outer,
                            top,
                            params.height,
                        ),
                        cadio_kernel::revolve::plane_for(axis),
                        axis,
                        params.angle.to_radians(),
                        Tolerance::default(),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                CUT_HOLE => {
                    let params = CutHoleParams::from_json(&feature.params).map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let target_id = params.id.as_deref().ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            format!("`{}` requires a target `id`", feature.id.qualified()),
                        )
                    })?;
                    let target = self.built_body(&built, feature, target_id)?;
                    let (hx, hy) = params.xy();
                    cadio_kernel::cut_through_hole(
                        target,
                        cadio_kernel::Hole::at(hx, hy, params.radius),
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                PLACE | OCCURRENCE => {
                    let msg = "unresolved placement".to_owned();
                    let (pose, target) =
                        placement.ok_or_else(|| self.refusal(&feature.command, feature, msg))?;
                    pose.apply(&target)
                }
                CUT => {
                    let p: CutBodiesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|e| self.refusal("params", feature, e.to_string()))?;
                    let target = self.built_body(&built, feature, &p.target)?;
                    let tool = self.built_body(&built, feature, &p.tool)?;
                    cadio_kernel::boolean::cut_journalled(target, tool)
                        .map_err(|error| self.refusal(CUT, feature, error.to_string()))?
                        .0
                }
                BOOLEAN => {
                    cadio_model::commands::validate_record(BOOLEAN, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: BooleanParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let bodies = params
                        .inputs()
                        .map(|name| self.built_body(&built, feature, name))
                        .collect::<Result<Vec<_>, _>>()?;
                    cadio_kernel::fuse::combine(&params, &bodies, Tolerance::default())
                        .map(|result| result.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                }
                cadio_model::commands::SHELL => {
                    let params: ShellParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    selectors::eval_native_shell(target, lineage.journal(&params.id), &params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                FILLET => {
                    let params: FilletParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    self.eval_fillet(feature, target, lineage.journal(&params.id), &params)?
                }
                CHAMFER => {
                    cadio_model::commands::validate_record(CHAMFER, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ChamferParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    selectors::eval_native_chamfer(target, lineage.journal(&params.id), &params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                FILLET_TRITANGENT => {
                    cadio_model::commands::validate_record(FILLET_TRITANGENT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletTritangentParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_a = resolve_face_selector(target, params.face_a)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let face_b = resolve_face_selector(target, params.face_b)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let face_c_remove = resolve_face_selector(target, params.face_c_remove)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut body = cadio_kernel::blend::fillet_tritangent(
                        target,
                        face_a,
                        face_b,
                        face_c_remove,
                        Tolerance::default(),
                    )
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                FILLET_FACE_TO_FACE => {
                    cadio_model::commands::validate_record(FILLET_FACE_TO_FACE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletFaceToFaceParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_a = resolve_face_selector(target, params.face_a)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let face_b = resolve_face_selector(target, params.face_b)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut body = cadio_kernel::blend::fillet_face_to_face(
                        target,
                        face_a,
                        face_b,
                        params.radius,
                        Tolerance::default(),
                    )
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                FILLET_VERTEX_SETBACK => {
                    cadio_model::commands::validate_record(FILLET_VERTEX_SETBACK, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletVertexSetbackParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let vertex = resolve_vertex_selector(target, params.vertex)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut body = if params.edge_setbacks.is_empty() {
                        cadio_kernel::blend::fillet_vertex_setback(
                            target,
                            vertex,
                            params.radius,
                            params.setback,
                            Tolerance::default(),
                        )
                    } else {
                        let mut specs = Vec::with_capacity(params.edge_setbacks.len());
                        for spec in &params.edge_setbacks {
                            let edge = resolve_single_edge(target, None, Some(spec.edge))
                                .or_else(|_| {
                                    usize::try_from(spec.edge)
                                        .map_err(|_| format!("invalid edge selector {}", spec.edge))
                                        .and_then(|idx| {
                                            resolve_single_edge(target, Some(idx), None)
                                        })
                                })
                                .map_err(|reason| {
                                    self.refusal(&feature.command, feature, reason)
                                })?;
                            specs.push(cadio_kernel::blend::VertexEdgeSetback {
                                edge,
                                radius: spec.radius,
                                setback: spec.setback,
                            });
                        }
                        cadio_kernel::blend::fillet_vertex_setback_per_edge(
                            target,
                            vertex,
                            &specs,
                            Tolerance::default(),
                        )
                    }
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                FILLET_VARIABLE => {
                    cadio_model::commands::validate_record(FILLET_VARIABLE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FilletVariableParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mut target_edges = Vec::new();
                    if params.edge.is_some() || params.edge_id.is_some() {
                        let eid = resolve_single_edge(target, params.edge, params.edge_id)
                            .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                        target_edges.push(eid);
                    }
                    if params.edges.is_some() || params.edge_ids.is_some() {
                        let extra = resolve_edge_list(
                            target,
                            params.edges.as_deref(),
                            params.edge_ids.as_deref(),
                            None,
                            false,
                            None,
                        )
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                        for eid in extra {
                            if !target_edges.contains(&eid) {
                                target_edges.push(eid);
                            }
                        }
                    }
                    let law = match &params.law {
                        Some(FilletRadiusLaw::Linear { r0, r1 }) => {
                            cadio_kernel::blend::RadiusLaw::Linear {
                                start: *r0,
                                end: *r1,
                            }
                        }
                        Some(FilletRadiusLaw::Smooth { r0, r1 }) => {
                            cadio_kernel::blend::RadiusLaw::Smooth {
                                start: *r0,
                                end: *r1,
                            }
                        }
                        Some(FilletRadiusLaw::Table { samples }) => {
                            cadio_kernel::blend::RadiusLaw::Table(samples.clone())
                        }
                        None => cadio_kernel::blend::RadiusLaw::Linear {
                            start: params.r0,
                            end: params.r1,
                        },
                    };
                    let mut body = if let Some(chordal_width) = params.chordal_width {
                        cadio_kernel::blend::fillet_edges_chordal(
                            target,
                            &target_edges,
                            chordal_width,
                            Tolerance::default(),
                        )
                        .map(|res| res.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else if params.continuity == Some(BlendContinuityMode::G2) {
                        cadio_kernel::blend::fillet_edges_variable_with_continuity(
                            target,
                            &target_edges,
                            law.clone(),
                            cadio_kernel::blend::BlendContinuity::G2Curvature,
                            Tolerance::default(),
                        )
                        .map(|res| res.body)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                    } else {
                        match cadio_kernel::blend::fillet_edges_variable(
                            target,
                            &target_edges,
                            law.clone(),
                            Tolerance::default(),
                        ) {
                            Ok(res) => res.body,
                            Err(primary_err) if target_edges.len() == 1 => {
                                let edge_id = target_edges[0];
                                match law {
                                    cadio_kernel::blend::RadiusLaw::Linear { start, end }
                                    | cadio_kernel::blend::RadiusLaw::Smooth { start, end } => {
                                        cadio_kernel::fillet_variable::fillet_edge_variable(
                                            target,
                                            edge_id,
                                            start,
                                            end,
                                            Tolerance::default(),
                                        )
                                        .map(|res| res.body)
                                        .map_err(|_| {
                                            self.refusal(
                                                &feature.command,
                                                feature,
                                                primary_err.to_string(),
                                            )
                                        })?
                                    }
                                    _ => {
                                        return Err(self.refusal(
                                            &feature.command,
                                            feature,
                                            primary_err.to_string(),
                                        ));
                                    }
                                }
                            }
                            Err(primary_err) => {
                                return Err(self.refusal(
                                    &feature.command,
                                    feature,
                                    primary_err.to_string(),
                                ));
                            }
                        }
                    };
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                DRAFT => {
                    cadio_model::commands::validate_record(DRAFT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DraftParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = match &params.selector {
                        Some(sel) => selectors::resolve_native_face_selector(
                            target,
                            lineage.journal(&params.id),
                            sel,
                        ),
                        None => {
                            resolve_face_list(target, &params.faces, params.face_ids.as_deref())
                        }
                    }
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let neutral_plane = resolve_plane_ref(
                        &datum_planes,
                        &params.neutral_plane,
                        params.unit.as_deref(),
                        &self.name,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let pull_direction = resolve_direction_ref(
                        &datum_axes,
                        &datum_planes,
                        &params.pull_direction,
                        &self.name,
                    )
                    .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::draft::draft_faces(
                        target,
                        &face_ids,
                        neutral_plane,
                        pull_direction,
                        params.angle_degrees.to_radians(),
                        Tolerance::default(),
                    )
                    .map(|res| res.body)
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                SWEEP => {
                    cadio_model::commands::validate_record(SWEEP, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: SweepParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_sweep(feature, &params, &profiles, &datum_planes, &sketches_3d)?
                }
                LOFT => {
                    cadio_model::commands::validate_record(LOFT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: LoftParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_loft(feature, &params, &profiles, &datum_planes, &datum_axes)?
                }
                EXTRUDE_TO_LIMIT => {
                    cadio_model::commands::validate_record(EXTRUDE_TO_LIMIT, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ExtrudeToLimitParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    self.eval_extrude_to_limit(feature, &params, &profiles, &datum_planes, &built)?
                }
                OFFSET_FACES => {
                    cadio_model::commands::validate_record(OFFSET_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: OffsetFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::offset_faces(target, &face_ids, params.distance).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                MOVE_FACES => {
                    cadio_model::commands::validate_record(MOVE_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: MoveFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let translation = cadio_model::Vector3::new(
                        params.translation[0],
                        params.translation[1],
                        params.translation[2],
                    );
                    cadio_kernel::direct::move_faces(target, &face_ids, translation).map_err(
                        |error| self.refusal(&feature.command, feature, error.to_string()),
                    )?
                }
                REPLACE_FACE => {
                    cadio_model::commands::validate_record(REPLACE_FACE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ReplaceFaceParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_id = resolve_face_selector(target, params.face)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let surface = params
                        .surface
                        .to_surface_def()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::replace_face(target, face_id, surface, params.sense)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                }
                DELETE_FACES => {
                    cadio_model::commands::validate_record(DELETE_FACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DeleteFacesParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let face_ids = resolve_face_selectors(target, &params.faces)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    cadio_kernel::direct::delete_faces(target, &face_ids).map_err(|error| {
                        self.refusal(&feature.command, feature, error.to_string())
                    })?
                }
                DEFEATURE => {
                    cadio_model::commands::validate_record(DEFEATURE, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: DefeatureParams = serde_json::from_value(feature.params.clone())
                        .map_err(|err| {
                            let msg = format!("`{}`: {err}", feature.id.qualified());
                            self.refusal("params", feature, msg)
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mut tolerance = target.tolerance;
                    if let Some(v) = params.linear_tolerance
                        && !tolerance.set_linear(v)
                    {
                        let msg = format!("`linear_tolerance` {v} must be finite and positive");
                        return Err(self.refusal(&feature.command, feature, msg));
                    }
                    if let Some(v) = params.angular_tolerance
                        && !tolerance.set_angular(v)
                    {
                        let msg = format!("`angular_tolerance` {v} must be finite and positive");
                        return Err(self.refusal(&feature.command, feature, msg));
                    }
                    use cadio_kernel::recognition as rec;
                    match params.mode {
                        DefeatureMode::Holes => rec::defeature_holes(target, tolerance),
                        DefeatureMode::Chamfers => rec::defeature_chamfers(target, tolerance),
                        DefeatureMode::Pockets => rec::defeature_pockets(target, tolerance),
                        DefeatureMode::Faces => {
                            let face_ids = resolve_face_selectors(target, &params.faces)
                                .map_err(|r| self.refusal(&feature.command, feature, r))?;
                            rec::defeature_faces(target, &face_ids)
                        }
                    }
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?
                }
                HEAL => {
                    cadio_model::commands::validate_record(HEAL, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: HealParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let options = if params.preset.as_deref() == Some("industrial") {
                        cadio_kernel::heal::HealOptions::industrial()
                    } else {
                        cadio_kernel::heal::HealOptions {
                            sew_tolerance: params.sew_tolerance,
                            min_edge_length: params.min_edge_length,
                            resync_pcurves: params.resync_pcurves,
                            fix_orientation: params.fix_orientation,
                            canonicalize_surfaces: false,
                            ..Default::default()
                        }
                    };
                    let (healed, _report) = cadio_kernel::heal::heal_body(target, options)
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?;
                    healed
                }
                CONCATENATE_SURFACES => {
                    cadio_model::commands::validate_record(CONCATENATE_SURFACES, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: ConcatenateSurfacesParams =
                        serde_json::from_value(feature.params.clone()).map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let surfaces = params
                        .patches
                        .iter()
                        .map(NurbsSurfaceSpec::to_nurbs_surface)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let continuity = match params.continuity.as_str() {
                        "G2" => cadio_kernel::nurbs_ops::Continuity::G2,
                        _ => cadio_kernel::nurbs_ops::Continuity::G1,
                    };
                    let tol = params.tolerance.unwrap_or(Tolerance::default().linear());
                    let joined =
                        cadio_kernel::nurbs_ops::concatenate_surfaces_u(&surfaces, continuity, tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    nurbs_surfaces_to_sheet_body(&[joined], Tolerance::default())
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                FILL_N_SIDED => {
                    cadio_model::commands::validate_record(FILL_N_SIDED, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: FillNSidedParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                        self.refusal(
                            "params",
                            feature,
                            format!("`{}`: {error}", feature.id.qualified()),
                        )
                    })?;
                    let curves = params
                        .curves
                        .iter()
                        .map(NurbsCurveSpec::to_nurbs_curve)
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let tangents: Vec<cadio_model::Vector3> = params
                        .tangents
                        .iter()
                        .map(|[x, y, z]| cadio_model::Vector3::new(*x, *y, *z))
                        .collect();
                    let tol = params.tolerance.unwrap_or(Tolerance::default().linear());
                    let patches =
                        cadio_kernel::nurbs_ops::fill_n_sided_patch(&curves, &tangents, tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    nurbs_surfaces_to_sheet_body(&patches, Tolerance::default())
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?
                }
                MIRROR => {
                    let params: MirrorParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let target = self.built_body(&built, feature, &params.id)?;
                    let mirror_plane = resolve_mirror_plane(&params, &datum_planes, &self.name)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let mut mirrored = target.mirrored(mirror_plane);
                    cadio_kernel::pcurve::fill_pcurves(&mut mirrored);
                    mirrored
                }
                PARTITION => {
                    cadio_model::commands::validate_record(PARTITION, &feature.params)
                        .map_err(|reason| self.refusal(&feature.command, feature, reason))?;
                    let params: PartitionParams = serde_json::from_value(feature.params.clone())
                        .map_err(|error| {
                            self.refusal(
                                "params",
                                feature,
                                format!("`{}`: {error}", feature.id.qualified()),
                            )
                        })?;
                    let mut body_refs = Vec::with_capacity(params.bodies.len());
                    for id in &params.bodies {
                        body_refs.push(self.built_body(&built, feature, id)?);
                    }
                    let tol = Tolerance::default();
                    let opts = cadio_kernel::fuse::FuseOptions {
                        fuzzy_tolerance: params.fuzzy_tolerance,
                        ..cadio_kernel::fuse::FuseOptions::default()
                    };
                    let res = cadio_kernel::cellular_partition::partition_mixed_bodies(
                        &body_refs, opts, tol,
                    )
                    .map_err(|error| self.refusal(&feature.command, feature, error.to_string()))?;
                    let rule = match &params.keep {
                        PartitionKeepMode::AllVolumes => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepAllVolumes
                        }
                        PartitionKeepMode::OnlyVolumes => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepOnlyVolumes
                        }
                        PartitionKeepMode::Sheets => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepSheets
                        }
                        PartitionKeepMode::Wires => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepWires
                        }
                        PartitionKeepMode::KeepOrigins { indices } => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::KeepOrigins(
                                indices.iter().copied().collect(),
                            )
                        }
                        PartitionKeepMode::ExcludeOrigins { indices } => {
                            cadio_kernel::cellular_partition::SelectiveKeepRule::ExcludeOrigins(
                                indices.iter().copied().collect(),
                            )
                        }
                    };
                    let mut body =
                        cadio_kernel::cellular_partition::select_cells(&res, &[rule], tol)
                            .map_err(|error| {
                                self.refusal(&feature.command, feature, error.to_string())
                            })?;
                    cadio_kernel::pcurve::fill_pcurves(&mut body);
                    body
                }
                cadio_model::commands::SHEET_BASE_FLANGE
                | cadio_model::commands::SHEET_EDGE_FLANGE
                | cadio_model::commands::SHEET_CORNER_RELIEF => {
                    let model = active_sheet_model.as_ref().ok_or_else(|| {
                        self.refusal(
                            &feature.command,
                            feature,
                            "missing sheet metal model state".to_owned(),
                        )
                    })?;
                    cadio_kernel::sheet_metal::build_sheet_metal_body(model, Tolerance::default())
                        .map_err(|error| {
                            self.refusal(&feature.command, feature, error.to_string())
                        })?
                }
                cadio_model::commands::MOLD_SHRINKAGE => {
                    crate::mold::eval_mold_feature(self, feature, &mut built, key)?
                }
                cadio_model::commands::MOLD_SPLIT => {
                    let (core_body, cavity_body) =
                        crate::mold::eval_mold_split_bodies(self, feature, &built)?;
                    if let Some(cid) = &split_core_id {
                        built.insert(cid.clone(), (core_body.clone(), split_core_key));
                    }
                    if let Some(cid) = &split_cavity_id {
                        built.insert(cid.clone(), (cavity_body.clone(), split_cavity_key));
                    }
                    #[cfg(feature = "std-fs")]
                    if let Some(cache) = cache {
                        cache.put(split_core_key, &core_body);
                        cache.put(split_cavity_key, &cavity_body);
                    }
                    cavity_body
                }
                cadio_model::commands::CREATE_PIPE_ROUTE
                | cadio_model::commands::CREATE_WIRE_HARNESS
                | cadio_model::commands::ADD_ROUTING_FITTING => {
                    crate::routing::eval_routing_feature(self, feature, &sketches_3d)?
                }
                cadio_model::commands::FAIR_CURVE
                | cadio_model::commands::FAIR_SURFACE
                | cadio_model::commands::MATCH_SURFACE
                | cadio_model::commands::SUBD_TO_NURBS
                | cadio_model::commands::NURBS_TO_SUBD => {
                    crate::surfacing::eval_surfacing_feature(self, feature, &built)?
                }
                other => {
                    return Err(self.refusal(
                        other,
                        feature,
                        format!(
                            "`{}` is a command the design source does not build a body from yet",
                            feature.id.qualified()
                        ),
                    ));
                }
            };
            #[cfg(feature = "std-fs")]
            if !is_mold_split && let Some(cache) = cache {
                cache.put(key, &body);
            }
            rebuilt += 1;
            record_built(&mut built, &mut lineage, &mut current, body);
        }
        current
            .map(|body| crate::cache::Build {
                // A part is turned about its own origin and then moved, by the same rule that
                // places an instance of it.
                body: self.placement.apply(&body),
                reused,
                rebuilt,
            })
            .ok_or_else(|| crate::rules::Refusal {
                capability: "build".to_owned(),
                entity: self.name.clone(),
                reason: "the part declares no feature".to_owned(),
                at: None,
            })
    }

    pub(crate) fn refusal(
        &self,
        capability: &str,
        feature: &Feature,
        reason: String,
    ) -> crate::rules::Refusal {
        crate::rules::Refusal {
            capability: capability.to_owned(),
            entity: self.name.clone(),
            reason,
            at: Some(feature.at.clone()),
        }
    }

    pub(crate) fn built_body<'a>(
        &self,
        built: &'a BTreeMap<String, (Body, u64)>,
        feature: &Feature,
        name: &str,
    ) -> Result<&'a Body, crate::rules::Refusal> {
        built
            .get(&self.resolve(name))
            .map(|(body, _)| body)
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
            })
    }

    fn extrude_box(
        &self,
        feature: &Feature,
        datum_planes: &BTreeMap<String, cadio_model::Plane>,
    ) -> Result<Body, crate::rules::Refusal> {
        let params: CreateBodyParams =
            serde_json::from_value(feature.params.clone()).map_err(|error| {
                self.refusal(
                    "params",
                    feature,
                    format!("`{}`: {error}", feature.id.qualified()),
                )
            })?;
        // The plane the source names is the plane the body is swept on, so the check answers
        // about the body the program describes.
        let plane = resolve_plane_word(datum_planes, params.plane.as_deref(), &self.name)
            .map_err(|reason| self.refusal("plane", feature, reason))?;
        cadio_kernel::extrude_on(
            &Profile::rectangle(params.width, params.height),
            plane,
            cadio_kernel::Limit::offset(params.below),
            cadio_kernel::Limit::offset(params.above),
            Tolerance::default(),
        )
        .map_err(|error| self.refusal("extrude", feature, error.to_string()))
    }
}

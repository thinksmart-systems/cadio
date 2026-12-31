use super::*;

/// The command and parameters a feature is rebuilt from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// Runtime evidence travels with the candidate geometry, including undo
    /// and dependent rebuilds. The program itself stores only the source path.
    #[serde(skip)]
    pub(super) inputs: std::sync::Arc<[imports::Input]>,
    pub command: String,
    pub params: serde_json::Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) direct_edits: Vec<m5::DirectEdit>,
    /// Snapshot of the `Sketch3D` centerline used to construct a routed pipe or wire harness so
    /// `observe.routing_bom` stays strictly consistent with the built body across later sketch
    /// edits, undo/redo, and replay.
    #[serde(skip)]
    pub(super) routing_sketch: Option<std::sync::Arc<cadio_model::Sketch3D>>,
}

impl Recipe {
    pub(super) fn is_boolean(&self) -> bool {
        matches!(self.command.as_str(), cadio_model::commands::BOOLEAN | CUT)
    }

    /// These operations consume placed operands and produce geometry in document coordinates.
    pub(super) fn solid_operation(&self) -> Option<&'static str> {
        if self.is_boolean() {
            Some("boolean")
        } else if self.command == cadio_model::commands::SHELL {
            Some("shell")
        } else {
            None
        }
    }

    pub fn new(command: impl Into<String>, params: serde_json::Value) -> Self {
        Self {
            command: command.into(),
            params,
            inputs: Default::default(),
            direct_edits: Vec::new(),
            routing_sketch: None,
        }
    }

    pub(super) fn with_routing_sketch(mut self, sketch: cadio_model::Sketch3D) -> Self {
        self.routing_sketch = Some(std::sync::Arc::new(sketch));
        self
    }
}

impl Session {
    /// Build a body from a recipe.
    ///
    /// One function for every kernel construction, so creating and editing cannot
    /// drift apart: an edit merges parameters and calls this.
    /// A path written the way a profile's points are: `0,0 10,0 10,10`.
    pub(super) fn sweep_path(text: &str) -> Result<Vec<cadio_model::Point2>, String> {
        let mut points = Vec::new();
        for pair in text.split_whitespace() {
            let (x, y) = pair
                .split_once(',')
                .ok_or_else(|| format!("`{pair}` is not a point: a path is written `x,y x,y`"))?;
            let number = |word: &str| -> Result<f64, String> {
                word.parse::<f64>()
                    .map_err(|_| format!("`{word}` is not a number"))
            };
            points.push(cadio_model::Point2::new(number(x)?, number(y)?));
        }
        if points.len() < 2 {
            return Err("a sweep needs a path: at least two points, written `x,y x,y`".to_owned());
        }
        Ok(points)
    }

    pub(super) fn build_recipe(
        &self,
        recipe: &mut Recipe,
        machining_round: Option<&Fillet>,
    ) -> Result<cadio_model::Body, String> {
        if recipe.is_boolean() {
            return self.rebuild_boolean(recipe, &boolean_params(recipe)?);
        }
        if recipe.command == cadio_model::commands::SHELL {
            let params: cadio_model::commands::ShellParams =
                serde_json::from_value(recipe.params.clone()).map_err(|error| error.to_string())?;
            let source = self.operand(&params.id)?;
            return self.evaluate_shell(&source, &params).map(|(body, _)| body);
        }
        if recipe.command == cadio_model::commands::SWEEP {
            let params: cadio_model::commands::SweepParams =
                serde_json::from_value(recipe.params.clone()).map_err(|error| error.to_string())?;
            if let Some(sketch_id) = params.spine_sketch_3d.as_deref() {
                let resolved = self.lower_sketch3d_spine_curve(sketch_id)?;
                let datum_planes = self.datum_planes_map();
                let datum_axes = self.datum_axes_map();
                let unavailable = self.unavailable_datums_map();
                return m4::build_sweep_standalone_with_spine(
                    &params,
                    Some(&resolved),
                    &datum_planes,
                    &datum_axes,
                    &unavailable,
                );
            }
        }
        let datum_planes = self.datum_planes_map();
        // The program retains the authored name. The working recipe must use
        // the same datum on later edits, even after rename and name reuse.
        if let Some(word) = recipe.params.get_mut("plane")
            && let Some((id, _)) = word.as_str().and_then(|name| datum_planes.get(name))
        {
            *word = serde_json::Value::from(*id);
        }
        let datum_axes = self.datum_axes_map();
        let unavailable = self.unavailable_datums_map();
        Self::build_with_datums(
            recipe,
            machining_round,
            &datum_planes,
            &datum_axes,
            &unavailable,
        )
    }

    pub fn build(recipe: &mut Recipe) -> Result<cadio_model::Body, String> {
        let empty_planes = std::collections::BTreeMap::new();
        let empty_axes = std::collections::BTreeMap::new();
        let empty_unavailable = std::collections::BTreeMap::new();
        Self::build_with_datums(recipe, None, &empty_planes, &empty_axes, &empty_unavailable)
    }

    fn build_with_datums(
        recipe: &mut Recipe,
        machining_round: Option<&Fillet>,
        datum_planes: &m4::DatumPlanes<'_>,
        datum_axes: &std::collections::BTreeMap<String, ([f64; 3], [f64; 3])>,
        unavailable_datums: &std::collections::BTreeMap<String, bool>,
    ) -> Result<cadio_model::Body, String> {
        // One set of parameter rules, in the model, for what the model's vocabulary owns.
        // When `plane` names an active construction datum plane, validate the remaining fields
        // without rejecting the datum identifier against the canonical `xy|xz|yz` list.
        let mut validation_params = recipe.params.clone();
        if matches!(
            recipe.command.as_str(),
            cadio_model::commands::CREATE_BODY
                | cadio_model::commands::CREATE_PROFILE
                | cadio_model::commands::MIRROR
        ) && let Some(plane_name) = validation_params
            .get("plane")
            .and_then(serde_json::Value::as_str)
            && datum_planes.contains_key(plane_name)
            && let Some(obj) = validation_params.as_object_mut()
        {
            obj.remove("plane");
        }
        cadio_model::commands::validate_record(&recipe.command, &validation_params)?;
        let value = |key: &str, default: f64| -> f64 {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_f64)
                .unwrap_or(default)
        };
        let word = |key: &str, default: &str| -> String {
            recipe
                .params
                .get(key)
                .and_then(serde_json::Value::as_str)
                .unwrap_or(default)
                .to_owned()
        };
        // Where the profile is drawn. Absent means the document plane, which is what
        // every earlier document assumed; a name that is not a plane is refused rather
        // than treated as the default.
        let plane = if recipe.command == cadio_model::commands::SWEEP
            || recipe.command == cadio_model::commands::LOFT
        {
            cadio_model::Plane::xy()
        } else {
            m4::resolve_plane_in_maps(
                datum_planes,
                datum_axes,
                recipe.params.get("plane").and_then(|v| v.as_str()),
                unavailable_datums,
            )?
        };

        // An imported body is re-read from its file on every rebuild, so an edited or missing
        // file is reported rather than silently keeping the geometry it had.
        if recipe.command == "doc.import_step" {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "an import needs the path it came from".to_owned())?;
            if let Some(text) = recipe
                .params
                .get("text")
                .and_then(serde_json::Value::as_str)
            {
                let (body, _) = cadio_exchange::step::parse_step_with_report(text)
                    .map_err(|error| format!("{path}: {error}"))?;
                return Ok(body);
            }
            let (input, bytes) = imports::Input::read(path)?;
            let (body, _) =
                cadio_exchange::step::parse_step_with_report(&String::from_utf8_lossy(&bytes))
                    .map_err(|error| format!("{path}: {error}"))?;
            recipe.inputs = [input].into();
            return Ok(body);
        }

        if recipe.command == "doc.import_dxf" || recipe.command == "doc.import_svg" {
            let path = recipe
                .params
                .get("path")
                .and_then(serde_json::Value::as_str)
                .ok_or_else(|| "a 2D import needs the path it came from".to_owned())?;
            let index = recipe
                .params
                .get("index")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0) as usize;
            let unit = recipe
                .params
                .get("unit")
                .and_then(serde_json::Value::as_str)
                .and_then(Unit::parse)
                .unwrap_or(Unit::Millimetre);
            let (input, bytes) = imports::Input::read(path)?;
            let profiles = imports::parse_profiles(&recipe.command, path, &bytes, unit)?;
            recipe.inputs = [input].into();
            let profile = profiles.get(index).ok_or_else(|| {
                format!(
                    "{path} states {} profiles, and this record names profile {index}",
                    profiles.len()
                )
            })?;
            return cadio_kernel::extrude_on(
                profile,
                plane,
                cadio_kernel::Limit::offset(value("below", cadio_model::commands::default_depth())),
                cadio_kernel::Limit::offset(value("above", cadio_model::commands::default_depth())),
                cadio_model::Tolerance::default(),
            )
            .map_err(|error| error.to_string());
        }

        if matches!(
            recipe.command.as_str(),
            "doc.import_assembly" | cadio_model::commands::IMPORT_SUBASSEMBLY
        ) {
            let path = recipe.params["path"]
                .as_str()
                .ok_or("an assembly import needs a source path")?;
            let id = recipe.params["source_id"]
                .as_str()
                .ok_or("an assembly import needs a source definition")?;
            if let Some(text) = recipe
                .params
                .get("text")
                .and_then(serde_json::Value::as_str)
            {
                return cadio_exchange::step::parse_assembly(text)
                    .map_err(|e| format!("{path}: {e}"))?
                    .instances
                    .into_iter()
                    .find(|i| i.product_id == id)
                    .map(|i| i.body)
                    .ok_or_else(|| format!("{path}: missing STEP product {id}"));
            }
            let path_obj = std::path::Path::new(path);
            let (input, bytes) = imports::Input::read(path)?;
            if path_obj
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("cadio"))
            {
                let text = std::str::from_utf8(&bytes).map_err(|e| format!("{path}: {e}"))?;
                let doc = cadio_model::Document::parse(text).map_err(|e| format!("{path}: {e}"))?;
                let source = program::replay_in_project(
                    &Registry::new(builtin()),
                    &doc,
                    program::ReplayLocation::file(path),
                )
                .map_err(|e| format!("{path}: {e}"))?;
                recipe.inputs = std::iter::once(input)
                    .chain(source.import_inputs().cloned())
                    .collect();
                return source
                    .document_feature(id)
                    .and_then(|f| f.body.as_deref())
                    .cloned()
                    .ok_or_else(|| format!("{path}: missing sub-assembly definition {id}"));
            }
            recipe.inputs = [input].into();
            return cadio_exchange::step::parse_assembly(&String::from_utf8_lossy(&bytes))
                .map_err(|e| format!("{path}: {e}"))?
                .instances
                .into_iter()
                .find(|i| i.product_id == id)
                .map(|i| i.body)
                .ok_or_else(|| format!("{path}: missing STEP product {id}"));
        }

        match recipe.command.as_str() {
            // A sweep carries its outline's recipe, so it rebuilds with no session and no id to
            // resolve: the record names the command and the parameters that made the outline.
            cadio_model::commands::WELD_MEMBER => {
                let params: cadio_model::commands::WeldMemberParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return super::weldment::build_weld_member_body(&params);
            }
            cadio_model::commands::SHEET_BASE_FLANGE => {
                let params: cadio_model::commands::SheetBaseFlangeParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return super::sheet_metal::build_sheet_base_flange_body(&params);
            }
            cadio_model::commands::SWEEP => {
                let params: cadio_model::commands::SweepParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_sweep_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::LOFT => {
                let params: cadio_model::commands::LoftParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_loft_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::EXTRUDE_TO_LIMIT => {
                let params: cadio_model::commands::ExtrudeToLimitParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                return m4::build_extrude_to_limit_standalone(
                    &params,
                    datum_planes,
                    datum_axes,
                    unavailable_datums,
                );
            }
            cadio_model::commands::CREATE_PROFILE => {
                let at = value("at", 0.0);
                let plane = cadio_model::Plane {
                    origin: plane.origin + plane.normal * at,
                    ..plane
                };
                cadio_kernel::extrude_on(
                    &Self::profile_from_recipe(recipe)?,
                    plane,
                    cadio_kernel::Limit::offset(value("below", 1.0)),
                    cadio_kernel::Limit::offset(value("above", 1.0)),
                    cadio_model::Tolerance::default(),
                )
            }
            cadio_model::commands::CREATE_BODY => return Recipe::rectangle(plane, value),
            "doc.revolve" => {
                let axis = cadio_model::Axis::parse(&word("axis", "z")).ok_or_else(|| {
                    format!(
                        "`{}` is not an axis to revolve about; write x, y or z",
                        word("axis", "z")
                    )
                })?;
                let inner = value("inner", 1.0);
                let outer = value("outer", 3.0);
                let top = match recipe.params.get("top").and_then(serde_json::Value::as_f64) {
                    Some(top) if top > 0.0 => top,
                    Some(_) if inner > 0.0 => outer,
                    Some(top) => top.max(0.0),
                    None => outer,
                };
                cadio_kernel::revolve::revolve_angle(
                    &cadio_kernel::revolve::ring_profile(inner, outer, top, value("height", 4.0)),
                    cadio_kernel::revolve::plane_for(axis),
                    axis,
                    value("angle", 360.0).to_radians(),
                    cadio_model::Tolerance::default(),
                )
            }
            "doc.cut_hole" | "doc.union_rod" => {
                let stock = Recipe::rectangle(plane, value)?;
                let edges = machining_round
                    .map(|round| round.longitudinal_edges(&stock))
                    .transpose()?;
                let base = recipe.apply_stock_edits(stock)?;
                let hole = cadio_kernel::Hole::at(
                    value("hole_x", 0.),
                    value("hole_y", 0.),
                    value("radius", 4.),
                );
                let result = if recipe.command == "doc.cut_hole" {
                    cadio_kernel::boolean::cut_through_hole_journalled(&base, hole)
                } else {
                    cadio_kernel::boolean::union_rod_with_reach(&base, hole, value("reach", 5.))
                }
                .map_err(|e| e.to_string())?;
                if let Some((round, edges)) = machining_round.zip(edges) {
                    let mapped =
                        cadio_kernel::direct::lineage::follow_edges(&base, &result, &edges)
                            .map_err(|e| e.to_string())?;
                    return Self::blend_on(&result.body, &mapped, round.radius);
                }
                return Ok(result.body);
            }
            "doc.create_slot" => {
                let height = value("height", 3.0);
                cadio_kernel::extrude_on(
                    &cadio_model::Profile::slot(value("length", 4.0), value("width", 1.0)),
                    plane,
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_model::Tolerance::default(),
                )
            }
            "doc.create_cylinder" => {
                let height = value("height", 3.0);
                cadio_kernel::extrude(
                    &cadio_model::Profile::circle(value("radius", 1.0)),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_kernel::Limit::offset(height * 0.5),
                    cadio_model::Tolerance::default(),
                )
            }
            cadio_model::commands::CREATE_COIL_SPRING => {
                let params: cadio_model::commands::CoilSpringParams =
                    serde_json::from_value(recipe.params.clone())
                        .map_err(|error| error.to_string())?;
                let spec = cadio_design::standard::springs::params_to_kernel_spec(&params);
                return cadio_kernel::spring::build_coil_spring(
                    &spec,
                    cadio_model::Tolerance::default(),
                )
                .map_err(|error| error.to_string());
            }
            "doc.torus" => {
                let major_radius = value("major_radius", 10.0);
                let minor_radius = value("minor_radius", 2.0);
                if let Some(inner_radius) = recipe
                    .params
                    .get("inner_radius")
                    .and_then(serde_json::Value::as_f64)
                {
                    cadio_kernel::torus_tube(
                        major_radius,
                        minor_radius,
                        inner_radius,
                        cadio_model::Tolerance::default(),
                    )
                } else {
                    cadio_kernel::torus(
                        major_radius,
                        minor_radius,
                        cadio_model::Tolerance::default(),
                    )
                }
            }
            other => return Err(format!("`{other}` cannot be rebuilt")),
        }
        .map_err(|error| error.to_string())
    }

    /// Change a feature's parameters and rebuild it: one undo step, and the
    /// previous body stays if the kernel refuses.
    pub fn set_feature_params(
        &mut self,
        id: &str,
        params: serde_json::Value,
    ) -> Result<Feature, String> {
        self.set_feature_params_with_constraints(id, params, None)
    }

    pub(crate) fn set_feature_params_with_constraints(
        &mut self,
        id: &str,
        params: serde_json::Value,
        constraints: Option<Vec<sketch_constraints::SketchConstraint>>,
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has nothing to rebuild"))?;
        if constraints.is_some() && recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!("`{id}` has no sketch constraints to replace"));
        }
        // An occurrence is not the part: it has no shape to rebuild. Two of its numbers are
        // its own — which definition it shows, and how many — and those are editable here so
        // a rebinding is one command; everything else belongs to the part or to `doc.place`.
        if recipe.command == "doc.occurrence" {
            return self.set_occurrence_params(id, index, params);
        }

        // A parameter the body's own recipe does not take is refused rather than merged:
        // it would sit in the document doing nothing, and a typo would look like a change
        // that had happened.
        let Some(known) = Self::known_params(&recipe.command) else {
            return Err(format!("`{}` takes no parameters to edit", recipe.command));
        };
        let Some(update) = params.as_object() else {
            return Err("parameters must be an object".to_owned());
        };
        for key in update.keys() {
            if !known.contains(&key.as_str()) {
                return Err(format!(
                    "`{}` has no parameter `{key}`; it takes {}",
                    recipe.command,
                    known.join(", ")
                ));
            }
        }

        let mut merged = recipe.params.clone();
        cadio_model::commands::recipe::apply_recipe_edit(
            cadio_model::commands::recipe::SET_PARAMS,
            &mut merged,
            &params,
        )?;

        let mut next_recipe = Recipe {
            params: merged,
            ..recipe
        };
        self.resolve_profile_projections(
            &mut next_recipe,
            index,
            self.document.features[index].placement,
        )?;
        if projection::has_projections(&next_recipe) || constraints.is_some() {
            let active = constraints
                .as_deref()
                .unwrap_or(&self.document.features[index].sketch_constraints);
            next_recipe = Self::solve_profile_constraints(id, next_recipe, active)?;
        }

        // A parameter edit keeps the fillet: it is part of the feature, not a one-off.
        let fillet = self.document.features[index].fillet.clone();
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let started = crate::time::Instant::now();
        let body = self.rounded_body(&mut next_recipe, fillet, top, four, false)?;

        let updated = self.commit_body_edit(index, body, None, |feature| {
            feature.recipe = Some(next_recipe);
            if let Some(constraints) = constraints {
                feature.sketch_constraints = constraints;
            }
            if let Some(size) = params.get("above").and_then(serde_json::Value::as_f64) {
                feature.size = size as f32;
            }
        })?;
        self.revision += 1;
        self.dirty = true;
        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        self.record_direct_feature_edit(id, elapsed_ms);
        Ok(updated)
    }

    /// Return the persisted 2D sketch constraints on feature `id`, or `&[]` if absent.
    pub fn sketch_constraints(&self, id: &str) -> &[sketch_constraints::SketchConstraint] {
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .map(|feature| feature.sketch_constraints.as_slice())
            .unwrap_or(&[])
    }

    /// Attach, replace, or clear persistent 2D sketch constraints on a `doc.create_profile`
    /// feature, re-solving vertices/arcs and rebuilding its 3D solid atomically.
    pub fn set_constraints(
        &mut self,
        id: &str,
        constraints: Vec<sketch_constraints::SketchConstraint>,
    ) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and has no sketch profile"))?;
        if recipe.command != cadio_model::commands::CREATE_PROFILE {
            return Err(format!(
                "`{id}` was built by `{}` and is not a `doc.create_profile` feature",
                recipe.command
            ));
        }

        if constraints.is_empty() {
            if self.document.features[index].sketch_constraints.is_empty() {
                return Ok(self.document.features[index].clone());
            }
            self.checkpoint();
            self.document.features[index].sketch_constraints.clear();
            self.invalidate_caches();
            return Ok(self.document.features[index].clone());
        }

        let mut next_recipe = Self::solve_profile_constraints(id, recipe, &constraints)?;
        let fillet = self.document.features[index].fillet.clone();
        let top = self.document.features[index].top_fillet;
        let four = self.document.features[index].four_edge;
        let body = self.rounded_body(&mut next_recipe, fillet, top, four, false)?;

        self.commit_body_edit(index, body, None, |feature| {
            feature.recipe = Some(next_recipe);
            feature.sketch_constraints = constraints;
        })
    }
}

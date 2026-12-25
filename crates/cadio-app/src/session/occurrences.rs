use super::*;

impl Session {
    /// Move a feature and refresh the dependents affected by its placement.
    pub fn place_feature(&mut self, id: &str, placement: Placement) -> Result<Feature, String> {
        let resolved_id = self.resolve_feature_alias(id).to_owned();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let normalised = placement.normalised();
        let dependents = self.dependent_bodies(
            index,
            self.document.features[index].body.clone(),
            Some(normalised),
            None,
            None,
        )?;
        self.checkpoint();
        self.document
            .base_placements
            .insert(resolved_id, normalised.to_occurrence_placement());
        links::apply_local_placement(&mut self.document.features[index], normalised);
        self.apply_dependent_changes(dependents);
        self.invalidate_scene_cache();
        Ok(self.document.features[index].clone())
    }

    /// Resolve a [`cadio_model::commands::MirrorParams`] plane into document-unit coordinates.
    pub fn resolve_mirror_plane(
        params: &cadio_model::commands::MirrorParams,
        doc_unit: Unit,
    ) -> Result<cadio_model::Plane, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(cadio_model::commands::MIRROR, &params_value)?;
        let base = cadio_model::commands::plane(params.plane.as_deref())?;
        let scale = doc_unit.length_scale_from(params.unit.as_deref())?;
        let origin = params
            .origin
            .map(|[x, y, z]| cadio_model::Point3::new(x * scale, y * scale, z * scale))
            .unwrap_or(base.origin);
        let normal = params
            .normal
            .map(|[x, y, z]| cadio_model::Vector3::new(x, y, z))
            .unwrap_or(base.normal);
        if !origin.x.is_finite() || !origin.y.is_finite() || !origin.z.is_finite() {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        if !normal.x.is_finite()
            || !normal.y.is_finite()
            || !normal.z.is_finite()
            || normal.normalized().is_none()
        {
            return Err("mirror plane normal must be finite and non-zero".to_owned());
        }
        Ok(cadio_model::Plane::new(origin, normal, base.x_axis))
    }

    fn build_mirrored_body(
        source: &Feature,
        plane: cadio_model::Plane,
    ) -> Result<cadio_model::Body, String> {
        let Some(body) = source.body.as_ref() else {
            return Err(format!(
                "`{}` is fixture geometry and has no solid body to mirror",
                source.id
            ));
        };
        let world_body = source.placement.apply_body(body);
        let mut mirrored = world_body.mirrored(plane);
        cadio_kernel::pcurve::fill_pcurves(&mut mirrored);
        cadio_kernel::validate::validate(&mirrored)
            .map_err(|error| format!("mirrored body failed validation: {}", error.check()))?;
        Ok(mirrored)
    }

    /// Reflect an existing body feature across `plane` using exact B-Rep mirroring, refilling
    /// pcurves and validating the reflected solid in one undo step.
    pub fn mirror_feature(
        &mut self,
        id: &str,
        name: Option<&str>,
        plane: cadio_model::Plane,
    ) -> Result<Feature, String> {
        if id.trim().is_empty() {
            return Err("a mirror names the body it reflects, and this one names none".to_owned());
        }
        if !plane.origin.x.is_finite() || !plane.origin.y.is_finite() || !plane.origin.z.is_finite()
        {
            return Err("mirror plane origin must have finite coordinates".to_owned());
        }
        if !plane.normal.x.is_finite()
            || !plane.normal.y.is_finite()
            || !plane.normal.z.is_finite()
            || plane.normal.normalized().is_none()
        {
            return Err("mirror plane normal must be finite and non-zero".to_owned());
        }
        let unit_normal = plane
            .normal
            .normalized()
            .ok_or_else(|| "mirror plane normal must be finite and non-zero".to_owned())?;
        let normalized_plane = cadio_model::Plane::new(plane.origin, unit_normal, plane.x_axis);
        let source = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?
            .clone();
        let mirrored = Self::build_mirrored_body(&source, normalized_plane)?;
        let mirror_params = cadio_model::commands::MirrorParams {
            id: id.to_owned(),
            name: name.map(str::to_owned),
            plane: None,
            origin: Some([
                normalized_plane.origin.x,
                normalized_plane.origin.y,
                normalized_plane.origin.z,
            ]),
            normal: Some([
                normalized_plane.normal.x,
                normalized_plane.normal.y,
                normalized_plane.normal.z,
            ]),
            unit: None,
        };
        let recipe = Recipe::new(
            cadio_model::commands::MIRROR,
            serde_json::to_value(&mirror_params).map_err(|error| error.to_string())?,
        );
        self.checkpoint();
        let feature_id = self.take_id();
        let feature_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{} mirrored", source.name));
        let size = Self::body_extent(&mirrored) as f32;
        if let Some(source_body) = source.body.as_deref() {
            self.brep_scope
                .link_derived_feature(id, &feature_id, source_body, &mirrored, None);
        } else {
            self.brep_scope.seed_body(&feature_id, &mirrored);
        }
        self.document.features.push(Feature {
            id: feature_id.clone(),
            name: feature_name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: Some(std::sync::Arc::new(mirrored)),
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        self.document
            .features
            .last()
            .cloned()
            .ok_or_else(|| "the mirrored body vanished".to_owned())
    }

    // The first placement takes the definition's place in the view, in the
    // same undo step. Respect a subsequent explicit Show on that definition.
    fn hide_new_definition(&mut self, index: usize) {
        let source = &self.document.features[index];
        if !source.hidden && self.occurrences_of(&source.id).is_empty() {
            self.apply_hidden(index, true);
        }
    }

    fn occurrence_source(&self, definition: &str) -> Result<OccurrenceSource, String> {
        let resolved_def = self.resolve_feature_alias(definition).to_owned();
        let definition = resolved_def.as_str();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == definition)
            .ok_or_else(|| format!("no definition `{definition}` to occur"))?;
        let chain = self.chain_from(definition);
        if chain.iter().filter(|id| *id == definition).count() > 1 {
            return Err(format!(
                "`{definition}` already contains itself: {}",
                chain.join(" → ")
            ));
        }
        let source = &self.document.features[index];
        // A nested seed already contributes its pose when the assembly is
        // evaluated. Only the pattern transform belongs on the new parent.
        let (body, placement) = if source.occurrence().is_some() {
            (None, Placement::default())
        } else if let Some(body) = &source.body {
            (Some(body.clone()), source.placement)
        } else {
            return Err(format!(
                "`{definition}` has no body, so there is no part to place"
            ));
        };
        Ok(OccurrenceSource {
            index,
            body,
            name: source.name.clone(),
            placement,
        })
    }

    fn push_pattern_occurrence(
        &mut self,
        source: &OccurrenceSource,
        placement: Placement,
    ) -> Feature {
        let definition = &self.document.features[source.index].id;
        let body = source.body.clone();
        let placement = placement.normalised();
        let params = serde_json::json!({
            "definition": definition,
            "x": placement.x,
            "y": placement.y,
            "z": placement.z,
            "spin": placement.spin,
            "tilt": placement.tilt,
            "roll": placement.roll,
            "quantity": 1,
        });
        let recipe = Recipe::new(cadio_model::commands::OCCURRENCE, params);
        let id = self.take_id();
        let size = body
            .as_ref()
            .map(|body| Self::body_extent(body) as f32)
            .unwrap_or_default();
        let feature = Feature {
            id,
            name: source.name.clone(),
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body,
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        };
        self.document.features.push(feature.clone());
        feature
    }

    /// Expand a linear pattern into deterministic `doc.occurrence` features in one undo step.
    pub fn pattern_linear(
        &mut self,
        params: &cadio_model::commands::PatternLinearParams,
    ) -> Result<Vec<Feature>, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(
            cadio_model::commands::PATTERN_LINEAR,
            &params_value,
        )?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let def = self.occurrence_source(&params.definition)?;
        let dir = cadio_model::Vector3::new(
            params.direction[0],
            params.direction[1],
            params.direction[2],
        )
        .normalized()
        .ok_or_else(|| "pattern direction must be finite and non-zero".to_owned())?;
        let offset = params.offset.unwrap_or([0.0, 0.0, 0.0]);
        let spacing = params.spacing * scale;
        let base_offset = [offset[0] * scale, offset[1] * scale, offset[2] * scale];

        self.checkpoint();
        self.hide_new_definition(def.index);
        let mut created = Vec::with_capacity(params.count as usize);
        for idx in 0..params.count {
            let step = (idx as f64) * spacing;
            let placement = Placement {
                x: def.placement.x + base_offset[0] + dir.x * step,
                y: def.placement.y + base_offset[1] + dir.y * step,
                z: def.placement.z + base_offset[2] + dir.z * step,
                ..def.placement
            };
            created.push(self.push_pattern_occurrence(&def, placement));
        }
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        Ok(created)
    }

    /// Expand a circular pattern around `(origin, axis)` into deterministic `doc.occurrence`
    /// features in one undo step.
    pub fn pattern_circular(
        &mut self,
        params: &cadio_model::commands::PatternCircularParams,
    ) -> Result<Vec<Feature>, String> {
        let params_value = serde_json::to_value(params).map_err(|error| error.to_string())?;
        cadio_model::commands::validate_record(
            cadio_model::commands::PATTERN_CIRCULAR,
            &params_value,
        )?;
        let scale = self.unit().length_scale_from(params.unit.as_deref())?;
        let def = self.occurrence_source(&params.definition)?;
        let axis = cadio_model::Vector3::new(params.axis[0], params.axis[1], params.axis[2])
            .normalized()
            .ok_or_else(|| "circular pattern axis must be finite and non-zero".to_owned())?;
        let axis_origin = [
            params.origin[0] * scale,
            params.origin[1] * scale,
            params.origin[2] * scale,
        ];
        let step_degrees = if params.count <= 1 {
            0.0
        } else if (params.angle_degrees.abs() - 360.0).abs() <= 1e-6 {
            params.angle_degrees / (params.count as f64)
        } else {
            params.angle_degrees / ((params.count - 1) as f64)
        };
        let base_rel = [
            def.placement.x - axis_origin[0],
            def.placement.y - axis_origin[1],
            def.placement.z - axis_origin[2],
        ];
        let base_rot = mate_solver::euler_to_rotation_matrix(
            def.placement.spin,
            def.placement.tilt,
            def.placement.roll,
        );

        self.checkpoint();
        self.hide_new_definition(def.index);
        let mut created = Vec::with_capacity(params.count as usize);
        for idx in 0..params.count {
            let theta = ((idx as f64) * step_degrees).to_radians();
            let rot = pattern_axis_angle_matrix(axis, theta);
            let rotated_rel = pattern_mat_vec(rot, base_rel);
            let pos = [
                axis_origin[0] + rotated_rel[0],
                axis_origin[1] + rotated_rel[1],
                axis_origin[2] + rotated_rel[2],
            ];
            let combined = pattern_mat_mul(rot, base_rot);
            let (spin, tilt, roll) = mate_solver::rotation_matrix_to_euler(combined);
            let placement = Placement::from_degrees(pos[0], pos[1], pos[2], spin, tilt, roll);
            created.push(self.push_pattern_occurrence(&def, placement));
        }
        self.rollback = self.document.features.len();
        self.invalidate_caches();
        Ok(created)
    }

    /// Put a part in the document: a definition's body, seen in a position, this many times.
    ///
    /// The occurrence is not a copy of the part. It is a feature like any other — in the
    /// tree, suppressible, placeable, undoable — whose body is the definition's, and the
    /// kernel is never asked to build the same part twice.
    pub fn occurrence(
        &mut self,
        definition: &str,
        placement: Placement,
        quantity: i64,
        unit: Option<&str>,
    ) -> Result<&Feature, String> {
        self.occurrence_inner(definition, placement, quantity, unit, true, &[])
    }

    pub(super) fn occurrence_inner(
        &mut self,
        definition: &str,
        placement: Placement,
        quantity: i64,
        unit: Option<&str>,
        checkpoint: bool,
        parents: &[cadio_model::AssemblyFrame],
    ) -> Result<&Feature, String> {
        self.occurrence_inner_opts(
            definition, placement, quantity, unit, checkpoint, parents, false, false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn occurrence_inner_opts(
        &mut self,
        definition: &str,
        placement: Placement,
        quantity: i64,
        unit: Option<&str>,
        checkpoint: bool,
        parents: &[cadio_model::AssemblyFrame],
        grounded: bool,
        flexible: bool,
    ) -> Result<&Feature, String> {
        // The placement numbers are in the document's unit unless the record says
        // otherwise, and a record that says otherwise is refused rather than quietly
        // moved into a unit it did not mean.
        if let Some(name) = unit {
            let stated = Unit::parse(name)
                .ok_or_else(|| format!("`{name}` is not a unit; write mm, cm, m or in"))?;
            if stated != self.unit() {
                return Err(format!(
                    "this occurrence is written in {}, and the document is in {}: a placement \
                     cannot be expressed in a unit the document does not use",
                    stated.as_str(),
                    self.unit().as_str()
                ));
            }
        }
        if quantity < 1 {
            // The model's own words, so the kernel, the command surface and the documentation
            // quote one sentence.
            return Err(cadio_model::OccurrenceError::BadQuantity { quantity }.to_string());
        }
        let OccurrenceSource {
            index, body, name, ..
        } = self.occurrence_source(definition)?;
        let definition = &self.document.features[index].id;
        let name = if quantity > 1 {
            format!("{name} ×{quantity}")
        } else {
            name
        };
        let placement = placement.normalised();
        let local = placement.to_occurrence_placement().in_parent_frame(parents);
        let mut params = serde_json::json!({
            "definition": definition, "quantity":quantity,
            "x":local.x, "y":local.y, "z":local.z,
            "spin":local.spin,"tilt":local.tilt,"roll":local.roll,
        });
        if let Some(name) = unit {
            params["unit"] = serde_json::Value::from(name);
        }
        if !parents.is_empty() {
            params["assembly_path"] = serde_json::json!(parents);
        }
        if grounded {
            params["grounded"] = serde_json::Value::from(true);
        }
        if flexible {
            params["flexible"] = serde_json::Value::from(true);
        }
        let recipe = Recipe::new("doc.occurrence", params);
        if checkpoint {
            self.checkpoint();
        }
        let id = self.take_id();
        let size = body
            .as_ref()
            .map(|body| Self::body_extent(body) as f32)
            .unwrap_or_default();
        self.hide_new_definition(index);
        self.document.features.push(Feature {
            id,
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body,
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.document
            .features
            .last()
            .ok_or_else(|| "the occurrence vanished".to_owned())
    }

    /// Record a fit between two parts: an intent, with no geometry of its own.
    ///
    /// The gap is measured by the check, which reads the same declaration; the record is what
    /// makes the intent part of the program, so a reviewer reads it in the saved text and the
    /// window replays it beside the parts it is about.
    pub fn fit(&mut self, params: &serde_json::Value) -> Result<&Feature, String> {
        cadio_model::commands::validate_record(cadio_model::commands::FIT, params)?;
        let fit: cadio_model::commands::FitParams =
            serde_json::from_value(params.clone()).map_err(|error| error.to_string())?;
        let recipe = Recipe::new(cadio_model::commands::FIT, params.clone());
        let id = self.take_id();
        self.checkpoint();
        self.document.features.push(Feature {
            id,
            name: format!("fit {} ↔ {}", fit.a, fit.b),
            geometry: false,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: 0.0,
            body: None,
            recipe: Some(recipe),
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.document
            .features
            .last()
            .ok_or_else(|| "the fit vanished".to_owned())
    }

    /// The bill of materials, computed from the structure: what the document holds, how
    /// many of each, and what they add up to.
    ///
    /// Never an entered list: every row is the occurrences of one definition summed, so
    /// editing the part changes the total and nothing here is maintained by hand. Rows
    /// come in the order the definitions are first placed, which is a stable order.
    pub fn bom(&self) -> Vec<BomRow> {
        let mut rows: Vec<(&Feature, i64)> = Vec::new();
        let (counts, _) = self.leaf_occurrence_counts();
        for feature in self.computed_features().iter().filter(|f| !f.suppressed) {
            if let Some(&quantity) = counts.get(&feature.id) {
                rows.push((feature, quantity));
            }
        }
        let mut out: Vec<BomRow> = rows
            .into_iter()
            .filter(|(part, _)| {
                !part
                    .recipe
                    .as_ref()
                    .is_some_and(|r| r.command == cadio_model::commands::WELD_MEMBER)
            })
            .map(|(part, quantity)| BomRow::of(self, part, quantity, self.unit()))
            .collect();
        out.extend(self.weldment_bom_rows());
        out
    }

    /// Return `(active_counts, referenced_definitions)` mapping each leaf definition `feature.id`
    /// to its active placed occurrence multiplicity and the set of all leaf definitions referenced
    /// by at least one occurrence (even when all its occurrences are suppressed).
    pub(super) fn leaf_occurrence_counts(
        &self,
    ) -> (
        std::collections::BTreeMap<String, i64>,
        std::collections::BTreeSet<String>,
    ) {
        let mut counts = std::collections::BTreeMap::new();
        let mut referenced = std::collections::BTreeSet::new();
        let contained: Vec<String> = self
            .document
            .features
            .iter()
            .filter_map(|feature| feature.occurrence())
            .map(|occurrence| occurrence.definition)
            .collect();
        for feature in self
            .computed_features()
            .iter()
            .filter(|feature| !contained.contains(&feature.id))
        {
            let Some(occurrence) = feature.occurrence() else {
                continue;
            };
            let is_active = !feature.suppressed;
            let mut quantity = occurrence.count();
            let mut current = occurrence.definition.clone();
            let mut guard = 0;
            loop {
                guard += 1;
                if guard > 64 {
                    break;
                }
                let Some(definition) = self
                    .document
                    .features
                    .iter()
                    .find(|candidate| candidate.id == current)
                else {
                    break;
                };
                match definition.occurrence() {
                    Some(inner) => {
                        quantity *= inner.count();
                        current = inner.definition.clone();
                    }
                    None => {
                        if !definition.suppressed {
                            referenced.insert(definition.id.clone());
                            if is_active {
                                *counts.entry(definition.id.clone()).or_insert(0) += quantity;
                            }
                        }
                        break;
                    }
                }
            }
        }
        (counts, referenced)
    }

    /// The chain of definitions starting at `definition`, ending at the first part that has a
    /// body, at something that does not exist, or at an identity it has already seen.
    ///
    /// The walk is what makes a cycle detectable *before* it is created: rebinding `x` to
    /// `y` is a cycle exactly when `x` appears in the chain under `y`.
    fn chain_from(&self, definition: &str) -> Vec<String> {
        let mut visited: Vec<String> = Vec::new();
        let mut current = definition.to_owned();
        loop {
            visited.push(current.clone());
            let Some(feature) = self
                .document
                .features
                .iter()
                .find(|feature| feature.id == current)
            else {
                return visited;
            };
            match feature.occurrence() {
                Some(occurrence) => {
                    if visited.iter().any(|id| id == &occurrence.definition) {
                        visited.push(occurrence.definition.clone());
                        return visited;
                    }
                    current = occurrence.definition;
                }
                None => return visited,
            }
        }
    }

    /// The occurrences that name `id` as the definition they show.
    pub(super) fn occurrences_of(&self, id: &str) -> Vec<String> {
        self.document
            .features
            .iter()
            .filter(|feature| feature.occurrence_definition() == Some(id))
            .map(|feature| feature.id.clone())
            .collect()
    }

    /// Point every mirrored feature and occurrence at its upstream source's current body.
    ///
    /// An occurrence shows the part rather than a copy of it, and a mirrored feature reflects
    /// its upstream source, so any parameter or shape edit updates both downstream in order.
    pub(super) fn refresh_occurrences(&mut self) {
        self.refresh_occurrence_bodies();
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
    }

    pub(super) fn refresh_occurrence_bodies(&mut self) {
        for index in 0..self.document.features.len() {
            let Some(recipe) = self.document.features[index].recipe.clone() else {
                continue;
            };
            if recipe.command == cadio_model::commands::MIRROR
                && let Ok(mirrored) = self.reflected_body(&recipe)
            {
                let size = Self::body_extent(&mirrored) as f32;
                self.document.features[index].body = Some(std::sync::Arc::new(mirrored));
                self.document.features[index].size = size;
            }
        }
        let bodies: Vec<(String, std::sync::Arc<cadio_model::Body>)> = self
            .document
            .features
            .iter()
            .filter_map(|feature| Some((feature.id.clone(), feature.body.clone()?)))
            .collect();
        for feature in &mut self.document.features {
            let Some(occurrence) = feature.occurrence() else {
                continue;
            };
            if let Some((_, body)) = bodies.iter().find(|(id, _)| *id == occurrence.definition) {
                feature.body = Some(body.clone());
            }
        }
    }

    pub(super) fn reflected_body(&self, recipe: &Recipe) -> Result<cadio_model::Body, String> {
        let params: cadio_model::commands::MirrorParams =
            serde_json::from_value(recipe.params.clone()).map_err(|error| error.to_string())?;
        let plane = self.resolve_mirror_plane_with_datums(&params)?;
        let source = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == params.id)
            .ok_or_else(|| format!("no mirror source `{}`", params.id))?;
        Self::build_mirrored_body(source, plane)
    }

    /// Rebind an occurrence, or change how many of the part it stands for.
    ///
    /// A definition may be an assembly, so a rebinding is walked for a cycle before it is
    /// kept: a chain that returns to itself has no bottom for the bill to reach.
    pub(super) fn set_occurrence_params(
        &mut self,
        id: &str,
        index: usize,
        params: serde_json::Value,
    ) -> Result<Feature, String> {
        let Some(object) = params.as_object() else {
            return Err(format!(
                "`{id}` takes named parameters, and this is not an object"
            ));
        };
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` has no recipe"))?;
        for key in object.keys() {
            if key != "definition" && key != "quantity" {
                return Err(format!(
                    "`{id}` is an occurrence: it takes `definition` and `quantity`, not `{key}`; \
                     move it with `doc.place` and edit the part itself"
                ));
            }
        }

        let mut definition = recipe
            .params
            .get("definition")
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if let Some(value) = object.get("definition") {
            let Some(name) = value.as_str() else {
                return Err(format!(
                    "`{id}` needs a definition name, and this is not one"
                ));
            };
            definition = name.to_owned();
        }
        if let Some(value) = object.get("quantity") {
            let Some(quantity) = value.as_i64() else {
                return Err(format!(
                    "`{id}` needs a whole quantity, and this is not one"
                ));
            };
            if quantity < 1 {
                return Err(cadio_model::OccurrenceError::BadQuantity { quantity }.to_string());
            }
        }

        let definition = self.resolve_feature_alias(&definition).to_owned();
        // The new definition has to exist, and the chain from it must not come back here.
        let OccurrenceSource {
            index: source_index,
            body,
            name: source,
            ..
        } = self.occurrence_source(&definition)?;
        let chain = self.chain_from(&definition);
        if definition == id || chain.iter().any(|step| step == id) {
            return Err(format!(
                "`{id}` cannot show `{definition}`: the chain would come back to itself"
            ));
        }

        let Some(recipe_object) = recipe.params.as_object_mut() else {
            return Err("an occurrence's record is not an object".to_owned());
        };
        for (key, value) in object {
            recipe_object.insert(key.clone(), value.clone());
        }
        recipe_object.insert("definition".to_owned(), serde_json::json!(definition));
        if !recipe_object.contains_key("quantity") {
            recipe_object.insert("quantity".to_owned(), serde_json::json!(1));
        }

        let name = {
            let quantity = recipe
                .params
                .get("quantity")
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(1);
            if quantity > 1 {
                format!("{source} ×{quantity}")
            } else {
                source
            }
        };
        let dependents = self.dependent_bodies(index, body.clone(), None, None, Some(&recipe))?;
        self.checkpoint();
        self.hide_new_definition(source_index);
        let size = body
            .as_deref()
            .map_or(0.0, |body| Self::body_extent(body) as f32);
        if let Some(body) = body {
            self.replace_feature_body(index, body, None);
        } else {
            self.document.features[index].body = None;
        }
        let feature = &mut self.document.features[index];
        feature.recipe = Some(recipe);
        feature.size = size;
        feature.name = name;
        self.apply_dependent_changes(dependents);
        self.invalidate_caches();
        Ok(self.document.features[index].clone())
    }
}
struct OccurrenceSource {
    index: usize,
    body: Option<std::sync::Arc<cadio_model::Body>>,
    name: String,
    placement: Placement,
}

fn pattern_axis_angle_matrix(axis: cadio_model::Vector3, theta: f64) -> [[f64; 3]; 3] {
    let (s, c) = theta.sin_cos();
    let omc = 1.0 - c;
    let (x, y, z) = (axis.x, axis.y, axis.z);
    [
        [c + x * x * omc, x * y * omc - z * s, x * z * omc + y * s],
        [y * x * omc + z * s, c + y * y * omc, y * z * omc - x * s],
        [z * x * omc - y * s, z * y * omc + x * s, c + z * z * omc],
    ]
}

fn pattern_mat_vec(m: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    [
        m[0][0] * v[0] + m[0][1] * v[1] + m[0][2] * v[2],
        m[1][0] * v[0] + m[1][1] * v[1] + m[1][2] * v[2],
        m[2][0] * v[0] + m[2][1] * v[1] + m[2][2] * v[2],
    ]
}

fn pattern_mat_mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0; 3]; 3];
    for row in 0..3 {
        for col in 0..3 {
            out[row][col] = (0..3).map(|k| a[row][k] * b[k][col]).sum();
        }
    }
    out
}

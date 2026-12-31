use super::*;

impl Session {
    /// Adds a fixture body and returns the identity it created.
    /// Build a body with the kernel: one rectangle profile, two offset limits.
    ///
    /// One undo step, like any other committed change. A refusal carries the
    /// kernel's own reason, so a caller learns why rather than that it failed.
    pub fn create_body(
        &mut self,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
        plane: Option<String>,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut params = serde_json::json!({
            "width": width,
            "height": height,
            "below": below,
            "above": above,
        });
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        self.create_from(
            Recipe::new(cadio_model::commands::CREATE_BODY, params),
            name,
        )
    }

    /// Build a body of revolution: one profile swept about a world axis.
    ///
    /// The profile is the one a part like this is drawn with — a ring between two radii,
    /// optionally tapering to a smaller radius at the top — on a plane through the axis,
    /// and the axis is part of the recipe so reopening rebuilds the same solid.
    pub fn create_revolve(
        &mut self,
        spec: Revolve,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let Revolve {
            angle,
            inner,
            outer,
            top,
            height,
            axis,
        } = spec;
        let mut params = serde_json::json!({
            "inner": inner,
            "outer": outer,
            "height": height,
            "angle": angle,
        });
        // Zero at the top means the outer radius for a ring, and the axis apex for a solid
        // profile whose inner radius is already zero.
        let top = if top > 0.0 {
            top
        } else if inner > 0.0 {
            outer
        } else {
            0.0
        };
        params["top"] = serde_json::Value::from(top);
        if let Some(axis) = axis {
            params["axis"] = serde_json::Value::from(axis);
        }
        self.create_from(Recipe::new("doc.revolve", params), name)
    }

    /// Build an exact analytic helical coil spring solid (`doc.create_coil_spring`).
    pub fn create_coil_spring(
        &mut self,
        params: cadio_model::commands::CoilSpringParams,
    ) -> Result<&Feature, String> {
        params.validate()?;
        let name = params.name.clone();
        let mut value = serde_json::to_value(&params).map_err(|e| e.to_string())?;
        if let Some(obj) = value.as_object_mut() {
            obj.remove("name");
        }
        self.create_from(
            Recipe::new(cadio_model::commands::CREATE_COIL_SPRING, value),
            name,
        )
    }

    /// The parameters each recipe command reads, so an edit cannot name a parameter that
    /// would be merged, saved and then ignored.
    pub(super) fn known_params(command: &str) -> Option<&'static [&'static str]> {
        RECIPE_PARAMS
            .iter()
            .find(|(known, _)| *known == command)
            .map(|(_, params)| *params)
    }

    /// The identity the next created feature takes: the one a replay names, or the next
    /// free `f` number.
    pub(super) fn take_id(&mut self) -> String {
        match self.expected_id.take() {
            Some(id) => {
                if let Some(number) = id
                    .strip_prefix('f')
                    .and_then(|digits| digits.parse::<u32>().ok())
                    && number >= self.document.next_feature
                {
                    self.document.next_feature = number + 1;
                }
                id
            }
            None => loop {
                let id = format!("f{}", self.document.next_feature);
                self.document.next_feature += 1;
                if self.document_feature(&id).is_none() {
                    return id;
                }
            },
        }
    }

    /// Name the identity the next created feature takes, and clear it afterwards.
    pub fn expect_id(&mut self, id: Option<String>) {
        self.expected_id = id;
    }

    /// Whether the feature being built is a statement of a design source.
    pub fn set_statement_record(&mut self, statement: bool) {
        self.statement_record = statement;
    }

    pub(crate) fn register_feature_alias(&mut self, alias: &str, target: &str) {
        let resolved = self.resolve_feature_alias(target).to_owned();
        if alias != resolved {
            self.document
                .feature_aliases
                .insert(alias.to_owned(), resolved);
        }
    }

    pub(crate) fn resolve_feature_alias<'a>(&'a self, id: &'a str) -> &'a str {
        let mut current = id;
        for _ in 0..16 {
            let Some(next) = self.document.feature_aliases.get(current) else {
                return current;
            };
            if next == current || self.document.features.iter().any(|f| f.id == current) {
                return current;
            }
            current = next;
        }
        current
    }

    pub(super) fn push_feature(
        &mut self,
        recipe: Recipe,
        body: impl Into<std::sync::Arc<cadio_model::Body>>,
        name: Option<String>,
    ) -> String {
        let body = body.into();
        // A statement already states where its body is: the source's own coordinates are the
        // frame the check measures in, so a placement on top would show the part somewhere the
        // rules never looked. A clicked body has no such frame, and goes beside the last one.
        let anchored_profile = recipe.command == cadio_model::commands::CREATE_PROFILE
            && !cadio_model::Record::can_arrange(&recipe.command, &recipe.params);
        let placement = if (self.statement_record && self.beside.is_none())
            || anchored_profile
            || recipe.solid_operation().is_some()
        {
            Placement::default()
        } else {
            self.next_placement(Self::body_extent(&body))
        };
        let id = self.take_id();
        let name = name.unwrap_or_else(|| {
            // A design statement is named by its part: the source wrote `base/wall`, and a row
            // that reads "base" is what a person wrote down.
            if self.statement_record {
                id.split('/').next().unwrap_or(&id).to_owned()
            } else {
                match recipe.command.as_str() {
                    "doc.create_slot" => format!("Slot {id}"),
                    "doc.create_cylinder" => format!("Cylinder {id}"),
                    "doc.torus" => format!("Torus {id}"),
                    cadio_model::commands::CREATE_COIL_SPRING => format!("Coil Spring {id}"),
                    _ => format!("Body {id}"),
                }
            }
        });
        let size = match recipe.command.as_str() {
            "doc.create_slot" | "doc.create_cylinder" => {
                recipe.params["height"].as_f64().unwrap_or_default()
            }
            _ => Self::body_extent(&body),
        };
        self.brep_scope.seed_body(&id, &body);
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size: size as f32,
            body: Some(body),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        id
    }

    /// Where a newly built body goes: beside whatever is already there.
    ///
    /// A person's first act after creating two bodies is to look at both, so a new
    /// body is placed to the right of the last one instead of on top of it.
    pub(super) fn next_placement(&self, extent: f64) -> Placement {
        let previous = match self.beside.as_deref() {
            Some(id) => self.document_feature(id),
            None => self.document.features.last(),
        };
        let Some(last) = previous else {
            return Placement::default();
        };
        let Some(body) = last.body.as_ref() else {
            return Placement::default();
        };
        Placement::at(body.adjacent_x(last.placement.x, extent), 0., 0.)
    }

    /// How wide the docks were the last time this document was arranged.
    pub fn layout(&self) -> Option<(f32, f32)> {
        self.document.layout.map(|l| (l.browser, l.properties))
    }

    /// Remember the dock widths in the document, so reopening restores them.
    ///
    /// Deliberately not an edit: moving a dock does not change the model, so it does not
    /// bump the revision or mark the document dirty — a person who is only arranging the
    /// window should not be told they have unsaved work. The widths still travel with the
    /// next save, because saving writes them from here.
    pub fn set_layout(&mut self, browser: f32, properties: f32) {
        let layout = cadio_model::document::Layout {
            browser,
            properties,
        };
        self.document.layout = Some(layout);
    }

    /// The unit this document is written in.
    pub fn unit(&self) -> Unit {
        self.document.units
    }

    /// Take the unit from a document being replayed.
    pub fn set_units(&mut self, units: Unit) {
        self.document.units = units;
    }

    /// Engineering drawing title-block metadata for the active document.
    pub fn title_block(&self) -> cadio_kernel::hlr::TitleBlock {
        let mut tb = self.document.title_block.clone();
        tb.unit_label = self.unit().as_str().to_owned();
        tb
    }

    /// Update engineering drawing title-block fields in one undoable step.
    pub fn set_title_block(
        &mut self,
        title: Option<&str>,
        part_number: Option<&str>,
        author: Option<&str>,
        revision: Option<&str>,
    ) -> Result<cadio_kernel::hlr::TitleBlock, String> {
        if title.is_none() && part_number.is_none() && author.is_none() && revision.is_none() {
            return Err(
                "specify at least one title block field (`title`, `part_number`, `author`, or `revision`)"
                    .to_owned(),
            );
        }
        let check = |label: &str, value: Option<&str>| -> Result<Option<String>, String> {
            match value {
                Some(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        Err(format!("title block `{label}` cannot be empty"))
                    } else {
                        Ok(Some(trimmed.to_owned()))
                    }
                }
                None => Ok(None),
            }
        };
        let next_title = check("title", title)?;
        let next_part_number = check("part_number", part_number)?;
        let next_author = check("author", author)?;
        let next_revision = check("revision", revision)?;

        self.checkpoint();
        if let Some(v) = next_title {
            self.document.title_block.title = v;
        }
        if let Some(v) = next_part_number {
            self.document.title_block.part_number = v;
        }
        if let Some(v) = next_author {
            self.document.title_block.author = v;
        }
        if let Some(v) = next_revision {
            self.document.title_block.revision = v;
        }
        self.document.title_block.unit_label = self.unit().as_str().to_owned();
        Ok(self.title_block())
    }

    /// Width used for arranging new bodies.
    pub fn body_extent(body: &cadio_model::Body) -> f64 {
        body.layout_width()
    }

    /// Resolve a semantic edge selector against `body` using `target`'s accumulated lineage journal.
    pub(super) fn select_edges_for_feature(
        &self,
        body: &cadio_model::Body,
        target: &str,
        selector: &cadio_model::EdgeSelector,
    ) -> Result<Vec<cadio_model::EntityId>, String> {
        let resolved_id = self.resolve_feature_alias(target);
        cadio_kernel::selector::select_edges_required(
            body,
            self.brep_scope.feature_journal(resolved_id),
            selector,
        )
        .map_err(|error| error.to_string())
    }

    /// Resolve a semantic face selector against `body` using `target`'s accumulated lineage journal.
    pub(super) fn select_faces_for_feature(
        &self,
        body: &cadio_model::Body,
        target: &str,
        selector: &cadio_model::FaceSelector,
    ) -> Result<Vec<cadio_model::EntityId>, String> {
        let resolved_id = self.resolve_feature_alias(target);
        cadio_kernel::selector::select_faces_required(
            body,
            self.brep_scope.feature_journal(resolved_id),
            selector,
        )
        .map_err(|error| error.to_string())
    }

    /// Draft (taper) selected faces about a neutral plane along a pull direction in one undo step.
    pub fn draft_feature(
        &mut self,
        params: &cadio_model::commands::DraftParams,
    ) -> Result<Feature, String> {
        let params_value = serde_json::to_value(params).map_err(|e| e.to_string())?;
        cadio_model::commands::validate_record(cadio_model::commands::DRAFT, &params_value)?;
        let (index, body) = self.feature_body_index(&params.id, "draft")?;
        let mut rebinds = Vec::new();
        let face_ids = match &params.selector {
            Some(sel) => self.select_faces_for_feature(&body, &params.id, sel)?,
            None => super::m4::resolve_face_list(
                &body,
                &params.faces,
                params.face_ids.as_deref(),
                &self.brep_scope,
                &params.id,
                cadio_model::commands::DRAFT,
                &mut rebinds,
            )?,
        };
        let neutral_plane =
            self.resolve_plane_ref(&params.neutral_plane, params.unit.as_deref())?;
        let pull_direction = self.resolve_direction_ref(&params.pull_direction)?;
        let result = cadio_kernel::draft::draft_faces(
            &body,
            &face_ids,
            neutral_plane,
            pull_direction,
            params.angle_degrees.to_radians(),
            cadio_model::Tolerance::default(),
        )
        .map_err(|error| error.to_string())?;
        let updated = self.apply_body_edit(index, result.body, None, Some(&result.journal))?;
        for record in rebinds {
            self.brep_scope.record_rebind(record);
        }
        Ok(updated)
    }

    /// Hollow a body to a wall, leaving one face open.
    pub fn shell(
        &mut self,
        target: &str,
        wall: f64,
        open: Option<&str>,
    ) -> Result<&Feature, String> {
        let params = cadio_model::commands::ShellParams {
            id: target.to_owned(),
            wall,
            open: open.map(str::to_owned),
            ..Default::default()
        };
        self.shell_with_params(&params)
    }

    /// Hollow a body to a wall using typed [`cadio_model::commands::ShellParams`], supporting
    /// `open`, explicit `face_ids`, or a semantic `selector`.
    pub fn shell_with_params(
        &mut self,
        params: &cadio_model::commands::ShellParams,
    ) -> Result<&Feature, String> {
        cadio_model::commands::validate_record(
            cadio_model::commands::SHELL,
            &serde_json::to_value(params).map_err(|error| error.to_string())?,
        )?;
        let mut params = params.clone();
        params.id = self.resolve_feature_alias(&params.id).to_owned();
        let target = params.id.as_str();
        let body = self.operand(target)?;
        let (hollow, journal) = self.evaluate_shell(&body, &params)?;
        let recipe = Recipe::new(
            cadio_model::commands::SHELL,
            serde_json::to_value(&params).map_err(|error| error.to_string())?,
        );
        self.checkpoint();
        let made = self.push_feature(recipe, hollow, Some(format!("{target} shelled")));
        if let Some(hollow_body) = self
            .document
            .features
            .iter()
            .find(|feature| feature.id == made)
            .and_then(|feature| feature.body.clone())
        {
            self.brep_scope.link_derived_feature(
                target,
                &made,
                &body,
                hollow_body.as_ref(),
                Some(&journal),
            );
        }
        if let Some(feature) = self
            .document
            .features
            .iter_mut()
            .find(|feature| feature.id == target)
        {
            feature.suppressed = true;
        }
        self.document
            .features
            .iter()
            .position(|feature| feature.id == made)
            .map(|index| &self.document.features[index])
            .ok_or_else(|| "the shelled body vanished".to_owned())
    }

    pub(super) fn evaluate_shell(
        &self,
        body: &cadio_model::Body,
        params: &cadio_model::commands::ShellParams,
    ) -> Result<(cadio_model::Body, cadio_model::TopologyJournal), String> {
        if let Some(selector) = &params.selector {
            let open_faces = cadio_kernel::selector::select_faces_required(
                body,
                self.brep_scope.feature_journal(&params.id),
                selector,
            )
            .map_err(|error| error.to_string())?;
            cadio_kernel::shell::shell_faces_journalled(
                body,
                &open_faces,
                params.wall,
                cadio_model::Tolerance::default(),
            )
            .map_err(|error| error.to_string())
        } else if let Some(face_ids) = &params.face_ids {
            let open_faces: Vec<cadio_model::EntityId> = face_ids
                .iter()
                .copied()
                .map(cadio_model::EntityId::new)
                .collect();
            cadio_kernel::shell::shell_faces_journalled(
                body,
                &open_faces,
                params.wall,
                cadio_model::Tolerance::default(),
            )
            .map_err(|error| error.to_string())
        } else {
            cadio_kernel::shell::shell_journalled(body, params, cadio_model::Tolerance::default())
                .map_err(|error| error.to_string())
        }
    }

    /// Build a slot with the kernel: a rounded profile, two offset limits. The first
    /// shape whose boundary carries arcs, so it is also the first that exercises the
    /// cylindrical lateral faces.
    pub fn create_slot(
        &mut self,
        length: f64,
        width: f64,
        height: f64,
        plane: Option<String>,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut params = serde_json::json!({
            "length": length,
            "width": width,
            "height": height,
        });
        if let Some(plane) = plane {
            params["plane"] = serde_json::Value::from(plane);
        }
        let recipe = Recipe::new("doc.create_slot", params);
        self.create_from(recipe, name)
    }

    pub fn create_cylinder(
        &mut self,
        radius: f64,
        height: f64,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let recipe = Recipe::new(
            "doc.create_cylinder",
            serde_json::json!({ "radius": radius, "height": height }),
        );
        self.create_from(recipe, name)
    }

    pub fn create_torus(
        &mut self,
        major_radius: f64,
        minor_radius: f64,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        self.create_torus_with_inner(major_radius, minor_radius, None, name)
    }

    pub fn create_torus_with_inner(
        &mut self,
        major_radius: f64,
        minor_radius: f64,
        inner_radius: Option<f64>,
        name: Option<String>,
    ) -> Result<&Feature, String> {
        let mut params = serde_json::json!({
            "major_radius": major_radius,
            "minor_radius": minor_radius,
        });
        if let Some(inner_radius) = inner_radius {
            params["inner_radius"] = serde_json::Value::from(inner_radius);
        }
        let recipe = Recipe::new("doc.torus", params);
        self.create_from(recipe, name)
    }

    pub fn add_fixture_body(&mut self, name: Option<String>) -> String {
        self.checkpoint();
        self.append_body(name, 1.0)
    }

    /// How big a committed body is. One undo step, no more: a drag that lands
    /// on the value a feature already has changes nothing.
    pub fn set_feature_size(&mut self, id: &str, size: f32) -> Result<Feature, String> {
        if self
            .document
            .features
            .iter()
            .any(|feature| feature.id == id && feature.recipe.is_some())
        {
            return Err(format!(
                "`{id}` was built by the kernel: change its parameters instead of a single size"
            ));
        }
        if !SIZE_RANGE.contains(&size) {
            return Err(format!(
                "size {size} is outside {}..={}",
                SIZE_RANGE.start(),
                SIZE_RANGE.end()
            ));
        }
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].size == size {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].size = size;
        Ok(self.document.features[index].clone())
    }

    /// Suppress a feature, or bring it back. A suppressed body is not in the
    /// model: it is not painted, not picked and not framed by a fit. One undo
    /// step, and no step when the value does not change.
    pub fn set_feature_suppressed(
        &mut self,
        id: &str,
        suppressed: bool,
    ) -> Result<Feature, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].suppressed == suppressed {
            return Ok(self.document.features[index].clone());
        }
        if self.document.mates.is_empty() {
            self.checkpoint();
            self.document.features[index].suppressed = suppressed;
        } else {
            let mut staged = self.clone_document();
            staged.document.features[index].suppressed = suppressed;
            self.commit_assembly_edit(staged)?;
        }
        Ok(self.document.features[index].clone())
    }

    /// Hide a feature from the viewport while keeping it in the model, or
    /// bring it back. One undo step, and no step when the value does not
    /// change.
    pub fn set_feature_hidden(&mut self, id: &str, hidden: bool) -> Result<Feature, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].hidden == hidden {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.apply_hidden(index, hidden);
        Ok(self.document.features[index].clone())
    }

    pub(super) fn apply_hidden(&mut self, index: usize, hidden: bool) {
        let feature = &mut self.document.features[index];
        feature.hidden = hidden;
        if hidden {
            self.view
                .selection_mut()
                .forget(&cadio_viewer::EntityId::new(&feature.id));
        }
    }

    /// Rename a feature. Leading and trailing whitespace is trimmed, an empty
    /// name is refused, and a rename to the same name changes nothing.
    pub fn rename_feature(&mut self, id: &str, name: &str) -> Result<Feature, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("feature name cannot be empty".to_owned());
        }
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        if self.document.features[index].name == trimmed {
            return Ok(self.document.features[index].clone());
        }
        self.checkpoint();
        self.document.features[index].name = trimmed.to_owned();
        Ok(self.document.features[index].clone())
    }

    /// Remove a feature from the document. Undoable like any other edit, and
    /// the ids of the features that stay do not change.
    /// Delete several features as one edit: one checkpoint, one undo step.
    ///
    /// The panel acts on what is selected, and a selection of three bodies is one
    /// intent, not three.
    pub fn delete_features(&mut self, ids: &[String]) -> Result<Vec<String>, String> {
        let known: Vec<String> = self
            .document
            .features
            .iter()
            .map(|feature| feature.id.clone())
            .collect();
        if let Some(missing) = ids.iter().find(|id| !known.contains(id)) {
            return Err(format!("no feature `{missing}`"));
        }
        // Deleting a part and the occurrences that show it together is one intent, so
        // only an occurrence that survives the call blocks it.
        for id in ids {
            if let Some(mate) = self
                .document
                .mates
                .iter()
                .find(|mate| mate.parent.entity == *id || mate.child.entity == *id)
            {
                return Err(format!(
                    "`{id}` is referenced by mate `{}`; remove the mate first",
                    mate.id
                ));
            }
            let surviving: Vec<String> = self
                .occurrences_of(id)
                .into_iter()
                .filter(|occurrence| !ids.contains(occurrence))
                .collect();
            if !surviving.is_empty() {
                return Err(format!(
                    "`{id}` is used by occurrence {}; a definition cannot be deleted while an \
                     occurrence shows it",
                    surviving.join(", ")
                ));
            }
        }
        self.check_dependency_deletion(ids)?;
        self.checkpoint();
        let mut removed = Vec::new();
        for id in ids {
            self.document.base_placements.remove(id);
            if let Some(index) = self
                .document
                .features
                .iter()
                .position(|feature| &feature.id == id)
            {
                let gone = self.document.features.remove(index);
                self.view
                    .selection_mut()
                    .forget(&cadio_viewer::EntityId::new(&gone.id));
                if self.view.isolated.as_deref() == Some(gone.id.as_str()) {
                    self.view.isolated = None;
                }
                removed.push(gone.id);
            }
        }
        self.rollback = self.rollback.min(self.document.features.len());
        Ok(removed)
    }

    pub fn delete_feature(&mut self, id: &str) -> Result<String, String> {
        let Some(index) = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
        else {
            return Err(format!("no feature `{id}`"));
        };
        let used = self.occurrences_of(id);
        if !used.is_empty() {
            return Err(format!(
                "`{id}` is used by occurrence {}; a definition cannot be deleted while an \
                 occurrence shows it",
                used.join(", ")
            ));
        }
        if let Some(mate) = self
            .document
            .mates
            .iter()
            .find(|mate| mate.parent.entity == id || mate.child.entity == id)
        {
            return Err(format!(
                "`{id}` is referenced by mate `{}`; remove the mate first",
                mate.id
            ));
        }
        self.check_dependency_deletion(&[id.to_owned()])?;
        self.checkpoint();
        let removed = self.document.features.remove(index);
        self.document.base_placements.remove(&removed.id);
        // The bar cannot sit past the end of a shorter document.
        self.rollback = self.rollback.min(self.document.features.len());
        self.view
            .selection_mut()
            .forget(&cadio_viewer::EntityId::new(&removed.id));
        if self.view.isolated.as_deref() == Some(removed.id.as_str()) {
            self.view.isolated = None;
        }
        Ok(removed.id)
    }

    /// Append a finished body; the caller owns the checkpoint.
    fn append_body(&mut self, name: Option<String>, size: f32) -> String {
        let id = self.take_id();
        let name = name.unwrap_or_else(|| format!("Fixture body {id}"));
        self.document.features.push(Feature {
            id: id.clone(),
            name,
            geometry: true,
            suppressed: false,
            hidden: false,
            top_fillet: None,
            four_edge: None,
            fillet: None,
            size,
            body: None,
            recipe: None,
            placement: Placement::default(),
            sketch_constraints: Vec::new(),
            datum: None,
        });
        // A new feature is the last one, so the bar moves past it: adding a
        // body never leaves the model showing less than it did.
        self.rollback = self.document.features.len();
        id
    }
}

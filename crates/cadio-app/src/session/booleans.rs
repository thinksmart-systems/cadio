use super::*;

impl Session {
    /// Combine current bodies in document coordinates and retain their input identities.
    pub fn boolean(&mut self, a: &str, b: &str, operation: &str) -> Result<&Feature, String> {
        self.boolean_with(a, b, operation, None, &[])
    }

    pub fn boolean_with(
        &mut self,
        a: &str,
        b: &str,
        operation: &str,
        fuzzy_tolerance: Option<f64>,
        tools: &[String],
    ) -> Result<&Feature, String> {
        let operation = cadio_model::commands::boolean_word(operation)?;
        let params = cadio_model::commands::BooleanParams {
            a: self.resolve_feature_alias(a).to_owned(),
            b: self.resolve_feature_alias(b).to_owned(),
            operation: operation.to_owned(),
            fuzzy_tolerance,
            tools: tools
                .iter()
                .map(|id| self.resolve_feature_alias(id).to_owned())
                .collect(),
        };
        self.combine_features(
            cadio_model::commands::BOOLEAN,
            &params,
            format!("{a} {operation} {b}"),
        )
    }

    fn combine_features(
        &mut self,
        command: &'static str,
        params: &cadio_model::commands::BooleanParams,
        name: String,
    ) -> Result<&Feature, String> {
        let recipe = Recipe::new(
            command,
            serde_json::to_value(params).map_err(|e| e.to_string())?,
        );
        cadio_model::commands::validate_record(cadio_model::commands::BOOLEAN, &recipe.params)?;
        let inputs: Vec<_> = boolean_inputs(params).collect();
        if inputs
            .iter()
            .collect::<std::collections::BTreeSet<_>>()
            .len()
            != inputs.len()
        {
            return Err("a boolean needs distinct input bodies".to_owned());
        }
        let first = self.operand(&params.a)?;
        let (body, journal) = self.evaluate_boolean(command, &first, params)?;
        self.checkpoint();
        let id = self.push_feature(recipe, body, Some(name));
        let made = self
            .document
            .features
            .last()
            .expect("pushed boolean result");
        let made_body = made
            .body
            .as_deref()
            .expect("boolean result has a body")
            .clone();
        self.brep_scope
            .link_derived_feature(&params.a, &id, &first, &made_body, journal.as_ref());
        // Tag faces introduced by the tool operand (`params.b`) so `CreatedBy` / `SeamOf`
        // can address the exact cut/union tool faces without raw entity IDs.
        let parent_face_ids: std::collections::BTreeSet<cadio_model::EntityId> = first
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter().map(|face| face.id))
            .collect();
        let mut tool_face_ids: Vec<cadio_model::EntityId> = made_body
            .shells
            .iter()
            .flat_map(|shell| shell.faces.iter())
            .filter(|face| {
                // In a cylindrical cut, inward-facing cylindrical walls belong to the bore tool;
                // for general booleans, any face whose surface did not exist on the parent body
                // (or newly created face not descended from parent) belongs to the tool.
                let is_bore_wall = matches!(
                    made_body.surface(face.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                ) && face.sense == cadio_model::Sense::Reversed;
                is_bore_wall || !parent_face_ids.contains(&face.id)
            })
            .map(|face| face.id)
            .collect();
        // If every face got a fresh ID (e.g. rebuild boolean), prefer bore/non-parent-planar faces
        // when distinguishing tool faces from surviving parent faces.
        if tool_face_ids.len() == made_body.face_count() {
            let bore_only: Vec<cadio_model::EntityId> = made_body
                .shells
                .iter()
                .flat_map(|shell| shell.faces.iter())
                .filter(|face| {
                    matches!(
                        made_body.surface(face.surface),
                        Some(cadio_model::SurfaceDef::Cylinder { .. })
                    ) && face.sense == cadio_model::Sense::Reversed
                })
                .map(|face| face.id)
                .collect();
            if !bore_only.is_empty() {
                tool_face_ids = bore_only;
            }
        }
        self.brep_scope
            .tag_feature_faces(&id, &params.b, tool_face_ids.iter().copied());
        self.brep_scope.tag_feature_faces(&id, &id, tool_face_ids);
        for feature in &mut self.document.features {
            if inputs.contains(&feature.id.as_str()) {
                feature.suppressed = true;
            }
        }
        Ok(self
            .document
            .features
            .last()
            .expect("pushed boolean result"))
    }

    pub(super) fn evaluate_boolean(
        &self,
        command: &str,
        first: &cadio_model::Body,
        params: &cadio_model::commands::BooleanParams,
    ) -> Result<(cadio_model::Body, Option<cadio_model::TopologyJournal>), String> {
        use cadio_kernel::capability::BooleanOperation;

        let second = self.operand(&params.b)?;
        if command == CUT {
            return cadio_kernel::boolean::cut_journalled(first, &second)
                .map(|(body, journal)| (body, Some(journal)))
                .map_err(|e| e.to_string());
        }
        let operation = match params.operation.as_str() {
            "union" => BooleanOperation::Union,
            "intersection" => BooleanOperation::Intersection,
            _ => BooleanOperation::Removal,
        };
        let tools = params
            .tools
            .iter()
            .map(|id| self.operand(id))
            .collect::<Result<Vec<_>, _>>()?;
        Self::combine_solids_with_bodies(first, &second, &tools, operation, params.fuzzy_tolerance)
    }

    /// Combine two solids via the specialized analytic path, falling back to `general_fuse`
    /// when `solid_boolean::combine_bodies` returns `KernelError::Unsupported`.
    fn combine_solids_with_fuse_fallback(
        first: &cadio_model::Body,
        second: &cadio_model::Body,
        operation: cadio_kernel::capability::BooleanOperation,
    ) -> Result<(cadio_model::Body, Option<cadio_model::TopologyJournal>), String> {
        let tol = cadio_model::Tolerance::default();
        if let Some(body) =
            cadio_kernel::profiles::combine_matching_prisms(first, second, operation, tol)
        {
            return Ok((body, None));
        }
        match cadio_kernel::solid_boolean::combine_bodies(first, second, operation, tol) {
            Ok(body) => Ok((body, None)),
            Err(unsupported @ cadio_kernel::KernelError::Unsupported { .. }) => {
                match cadio_kernel::fuse::general_fuse(first, second, operation, tol) {
                    Ok(result) => Ok((result.body, Some(result.journal))),
                    Err(cadio_kernel::KernelError::Unsupported { .. }) => {
                        Err(unsupported.to_string())
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
            Err(error) => Err(error.to_string()),
        }
    }

    /// Combine two solids and any tool bodies under the stated fuzzy tolerance.
    ///
    /// A stated fuzzy tolerance only means something to the general cell decomposition, so it is
    /// stated there; without one the analytic pair keeps its place and its fallback.
    fn combine_solids_with_bodies(
        first: &cadio_model::Body,
        second: &cadio_model::Body,
        tools: &[std::sync::Arc<cadio_model::Body>],
        operation: cadio_kernel::capability::BooleanOperation,
        fuzzy_tolerance: Option<f64>,
    ) -> Result<(cadio_model::Body, Option<cadio_model::TopologyJournal>), String> {
        let tol = cadio_model::Tolerance::default();
        let options = cadio_kernel::fuse::FuseOptions {
            fuzzy_tolerance,
            ..Default::default()
        };
        if tools.is_empty() {
            if fuzzy_tolerance.is_none() {
                return Self::combine_solids_with_fuse_fallback(first, second, operation);
            }
            return match cadio_kernel::fuse::general_fuse_with_options(
                first, second, operation, options, tol,
            ) {
                Ok(result) => Ok((result.body, Some(result.journal))),
                // The analytic pair is still the honest answer when the decomposition refuses it.
                Err(cadio_kernel::KernelError::Unsupported { .. }) => {
                    Self::combine_solids_with_fuse_fallback(first, second, operation)
                }
                Err(error) => Err(error.to_string()),
            };
        }
        let mut bodies: Vec<&cadio_model::Body> = Vec::with_capacity(tools.len() + 2);
        bodies.push(first);
        bodies.push(second);
        bodies.extend(tools.iter().map(std::sync::Arc::as_ref));
        cadio_kernel::fuse::general_fuse_many(&bodies, operation, options, tol)
            .map(|result| (result.body, Some(result.journal)))
            .map_err(|error| error.to_string())
    }

    /// Read an operand's evaluated solid in document coordinates.
    pub(super) fn operand(&self, id: &str) -> Result<std::sync::Arc<cadio_model::Body>, String> {
        let feature = self
            .document_feature(self.resolve_feature_alias(id))
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let body = feature
            .body
            .as_ref()
            .ok_or_else(|| format!("`{id}` has no body to combine"))?;
        Ok(match feature.placement.apply_body(body) {
            std::borrow::Cow::Borrowed(_) => body.clone(),
            std::borrow::Cow::Owned(placed) => std::sync::Arc::new(placed),
        })
    }

    /// Union, subtract, or intersect the named solid features.
    pub fn combine_bodies(&mut self, a: &str, b: &str, operation: &str) -> Result<Feature, String> {
        self.boolean(a, b, operation).cloned()
    }

    /// Subtract a tool in its document frame and keep both input identities for rebuild.
    pub fn cut_with(&mut self, target: &str, tool: &str) -> Result<Feature, String> {
        let target = self.resolve_feature_alias(target);
        let tool = self.resolve_feature_alias(tool);
        if target == tool {
            return Err("a body cannot be cut out of itself".to_owned());
        }
        for id in [target, tool] {
            let feature = self
                .document_feature(id)
                .ok_or_else(|| format!("no feature `{id}`"))?;
            if feature.recipe.is_none() {
                return Err(format!("`{id}` is fixture geometry and has nothing to cut"));
            }
            if feature.occurrence().is_some() {
                return Err(format!(
                    "`{id}` is a part seen in a position, not the part: cut the definition"
                ));
            }
        }
        let params = cadio_model::commands::BooleanParams {
            a: target.to_owned(),
            b: tool.to_owned(),
            operation: "removal".to_owned(),
            fuzzy_tolerance: None,
            tools: Vec::new(),
        };
        self.combine_features(CUT, &params, format!("{target} cut by {tool}"))
            .cloned()
    }

    pub fn cut_hole(&mut self, id: &str, radius: f64) -> Result<Feature, String> {
        self.cut_hole_at(id, radius, 0.0, 0.0)
    }

    pub fn cut_hole_at(
        &mut self,
        id: &str,
        radius: f64,
        hole_x: f64,
        hole_y: f64,
    ) -> Result<Feature, String> {
        if !hole_x.is_finite() || !hole_y.is_finite() {
            return Err("the hole centre coordinates must be finite".to_owned());
        }
        let resolved_id = self.resolve_feature_alias(id).to_owned();
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == resolved_id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be cut"))?;
        if recipe.command == "doc.cut_hole" {
            return Err(format!("`{id}` already has a hole"));
        }
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a hole can only be cut through a box, not through `{}`",
                recipe.command
            ));
        }

        let Some(object) = recipe.params.as_object_mut() else {
            return Err("parameters must be an object".to_owned());
        };
        object.insert("hole_x".to_owned(), serde_json::json!(hole_x));
        object.insert("hole_y".to_owned(), serde_json::json!(hole_y));
        object.insert("radius".to_owned(), serde_json::json!(radius));
        self.finish_plate(index, recipe, "doc.cut_hole")
    }

    /// Merge a rod through a box feature.
    ///
    /// A union, in the one closure the kernel states: a z-parallel rod that passes
    /// entirely through the box with both ends outside it. The recipe becomes the
    /// union, so the rod rebuilds with its parameters.
    pub fn union_rod(&mut self, id: &str, radius: f64, reach: f64) -> Result<Feature, String> {
        let index = self
            .document
            .features
            .iter()
            .position(|feature| feature.id == id)
            .ok_or_else(|| format!("no feature `{id}`"))?;
        let mut recipe = self.document.features[index]
            .recipe
            .clone()
            .ok_or_else(|| format!("`{id}` is fixture geometry and cannot be merged with"))?;
        if recipe.command != cadio_model::commands::CREATE_BODY {
            return Err(format!(
                "a rod can only be merged with a box, not with `{}`",
                recipe.command
            ));
        }

        let Some(object) = recipe.params.as_object_mut() else {
            return Err("parameters must be an object".to_owned());
        };
        object.insert("hole_x".to_owned(), serde_json::json!(0.0));
        object.insert("hole_y".to_owned(), serde_json::json!(0.0));
        object.insert("radius".to_owned(), serde_json::json!(radius));
        object.insert("reach".to_owned(), serde_json::json!(reach));
        self.finish_plate(index, recipe, "doc.union_rod")
    }
}

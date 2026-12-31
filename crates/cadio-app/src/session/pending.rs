use super::*;

impl Pending {
    fn evaluate(&mut self) {
        match Session::build(&mut self.recipe) {
            Ok(body) => {
                self.body = Some(std::sync::Arc::new(body));
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }
}

impl Session {
    /// The feature being built, if any.
    pub fn pending(&self) -> Option<&Pending> {
        self.pending.as_ref()
    }

    /// Start building a feature with any construction command.
    ///
    /// One transaction at a time is the invariant the commit and cancel paths
    /// rely on, so a second begin is refused rather than replacing the first.
    /// The preview is a real build: a parameter set that the kernel refuses is
    /// reported now, not at commit time.
    pub fn begin_command(
        &mut self,
        command: &str,
        params: serde_json::Value,
    ) -> Result<(), String> {
        if self.pending.is_some() {
            return Err("a feature is already being built".to_owned());
        }
        let mut pending = Pending {
            recipe: Recipe::new(command, params),
            body: None,
            error: None,
        };
        pending.evaluate();
        if let Some(error) = &pending.error
            && *error == format!("`{command}` cannot be rebuilt")
        {
            return Err(error.clone());
        }
        self.pending = Some(pending);
        Ok(())
    }

    /// Change one parameter of the feature being built and rebuild its preview.
    ///
    /// A refused value keeps the previous preview and records the reason, so the
    /// panel can show what is wrong without the model disappearing.
    pub fn set_pending_param(&mut self, key: &str, value: serde_json::Value) -> Result<(), String> {
        let Some(pending) = self.pending.as_mut() else {
            return Err("no feature is being built".to_owned());
        };
        let Some(object) = pending.recipe.params.as_object_mut() else {
            return Err("pending parameters are not an object".to_owned());
        };
        object.insert(key.to_owned(), value);
        pending.evaluate();
        Ok(())
    }

    /// Commit the pending feature. That is one undo step, exactly like adding
    /// the same body outright, and the feature keeps its parameters so it can be
    /// rebuilt later.
    pub fn commit_pending(&mut self) -> Result<String, String> {
        let Some(pending) = self.pending.as_ref() else {
            return Err("no feature is being built".to_owned());
        };
        if let Some(error) = pending.error.clone() {
            return Err(format!("cannot commit: {error}"));
        }
        let Some(body) = pending.body.clone() else {
            return Err("cannot commit: nothing was built".to_owned());
        };
        let recipe = pending.recipe.clone();
        let command = recipe.command.clone();
        // The program keeps what the feature was built from, not the preview.
        let params = recipe.params.clone();
        self.checkpoint();
        let id = self.take_id();
        let name = match command.as_str() {
            cadio_model::commands::CREATE_BODY => format!("Box {id}"),
            "doc.create_cylinder" => format!("Cylinder {id}"),
            "doc.torus" => format!("Torus {id}"),
            "doc.create_slot" => format!("Slot {id}"),
            cadio_model::commands::CREATE_COIL_SPRING => format!("Coil Spring {id}"),
            other => format!("{other} {id}"),
        };
        let size = recipe
            .params
            .get("above")
            .or_else(|| recipe.params.get("height"))
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(1.0) as f32;
        let placement = self.next_placement(Self::body_extent(&body));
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
            size,
            body: Some(body),
            recipe: Some(recipe),
            placement,
            sketch_constraints: Vec::new(),
            datum: None,
        });
        self.rollback = self.document.features.len();
        self.pending = None;
        // A body committed from the preview is a step in the program like any
        // other: a document that cannot replay it cannot be reopened, and the
        // preview would be a place where the document quietly stops being a
        // program.
        self.record(&command, params, &serde_json::json!({}), vec![id.clone()]);
        Ok(id)
    }

    /// Drop the pending feature without touching the document, the history or,
    /// beyond the preview itself, the selection.
    pub fn cancel_pending(&mut self) -> bool {
        if self.pending.take().is_none() {
            return false;
        }
        // A pick of the preview addresses geometry that no longer exists.
        self.view
            .selection_mut()
            .forget(&cadio_viewer::EntityId::new(PENDING_ID));
        true
    }
}

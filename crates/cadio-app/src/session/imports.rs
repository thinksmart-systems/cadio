use super::*;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Input {
    path: std::path::PathBuf,
    pub(super) digest: String,
}

impl Input {
    /// Identify the original bytes, even for STEP names decoded lossily.
    pub(super) fn read(path: impl AsRef<std::path::Path>) -> Result<(Self, Vec<u8>), String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let input = Self {
            path: path.to_owned(),
            digest: cadio_model::content_digest(&bytes),
        };
        Ok((input, bytes))
    }
}

impl Session {
    pub(super) fn import_inputs(&self) -> impl Iterator<Item = &Input> + Clone {
        self.document
            .features
            .iter()
            .filter_map(|f| f.recipe.as_ref())
            .flat_map(|r| r.inputs.iter())
    }

    /// The text identifies the commands and paths. Append one fixed-size SHA-256
    /// per input in stable definition order to also identify the geometry they read.
    pub(crate) fn review_digest(&self, doc: &cadio_model::Document) -> String {
        let mut key = doc.digest().to_string();
        let mut inputs = self.import_inputs().peekable();
        if inputs.peek().is_none() {
            return key;
        }
        for input in inputs {
            key.push_str(&input.digest);
        }
        cadio_model::content_digest(key.as_bytes())
    }

    /// A reviewed update can intentionally replace an input. Check the new
    /// bytes in that case, plus every input used only by the open document.
    pub(super) fn check_imports(&self, proposal: Option<&Session>) -> Result<(), String> {
        let proposed = proposal.into_iter().flat_map(Session::import_inputs);
        let paths: std::collections::BTreeSet<_> =
            proposed.clone().map(|input| &input.path).collect();
        let base_only = self
            .import_inputs()
            .filter(|input| !paths.contains(&input.path));
        let mut checked = std::collections::BTreeMap::new();
        for input in proposed.chain(base_only) {
            let digest = checked
                .entry(&input.path)
                .or_insert_with(|| links::file_digest(&input.path));
            if digest.as_ref() != Some(&input.digest) {
                return Err(format!(
                    "import {} changed or is missing. Reload and review again",
                    input.path.display()
                ));
            }
        }
        Ok(())
    }
}

impl Session {
    /// Import one STEP part and retain its source for rebuild.
    pub fn import_step(&mut self, path: &str) -> Result<Feature, String> {
        let (feature, _) = self.import_step_with_report(path)?;
        Ok(feature)
    }

    /// Read a body out of a STEP file together with its non-mutating Stage 3 diagnostic report.
    pub fn import_step_with_report(
        &mut self,
        path: &str,
    ) -> Result<(Feature, cadio_exchange::StepImportReport), String> {
        let source = std::path::Path::new(path);
        let (input, bytes) = Input::read(path)?;
        let (body, report, imported_pmi) =
            cadio_exchange::step::parse_step_with_imported_pmi(&String::from_utf8_lossy(&bytes))
                .map_err(|error| match error {
                    cadio_exchange::StepError::IsAssembly => {
                        format!("{path}: use doc.import_assembly to retain placed instances")
                    }
                    other => format!("{path}: {other}"),
                })?;
        if report.unit != self.unit() {
            return Err(format!(
                "{path} is in {} and the document is in {}: importing across units needs a \
                 conversion this reader does not have",
                report.unit.as_str(),
                self.unit().as_str()
            ));
        }
        let prepared_pmi = if imported_pmi.pmi.is_empty() {
            None
        } else {
            Some(self.prepare_imported_step_pmi(imported_pmi)?)
        };
        let mut recipe = Recipe::new("doc.import_step", serde_json::json!({ "path": path }));
        recipe.inputs = [input].into();
        self.checkpoint();
        // The label also becomes the product name in a delivered assembly.
        let label = links::file_label(source);
        let id = self.push_feature(recipe, body, Some(format!("Imported {label}")));
        if let Some(mut prepared) = prepared_pmi {
            prepared.rebind_local_body(&id);
            self.apply_imported_step_pmi(prepared.pmi);
        }
        let feature = self
            .document_feature(&id)
            .cloned()
            .ok_or_else(|| "the imported body vanished".to_owned())?;
        Ok((feature, report))
    }

    /// Import closed 2D contours from DXF or SVG and extrude each `Profile` in one undo step.
    pub fn import_2d_profiles(
        &mut self,
        command_id: &str,
        path: &str,
        below: Option<f64>,
        above: Option<f64>,
        plane: Option<&str>,
        name: Option<String>,
    ) -> Result<Vec<String>, String> {
        if path.trim().is_empty() {
            return Err("name a path for the file: import path cannot be empty".to_owned());
        }
        let unit = self.unit();
        let below = below.unwrap_or_else(cadio_model::commands::default_depth);
        let above = above.unwrap_or_else(cadio_model::commands::default_depth);
        let plane_word = plane.unwrap_or("xy");
        let sketch_plane = cadio_model::commands::plane(Some(plane_word))?;

        let (input, bytes) = Input::read(path)?;
        let profiles = parse_profiles(command_id, path, &bytes, unit)?;
        if profiles.is_empty() {
            return Err(format!("{path}: contains no closed 2D contours"));
        }

        let tol = cadio_model::Tolerance::default();
        let mut bodies = Vec::with_capacity(profiles.len());
        for profile in &profiles {
            let body = cadio_kernel::extrude_on(
                profile,
                sketch_plane,
                cadio_kernel::Limit::offset(below),
                cadio_kernel::Limit::offset(above),
                tol,
            )
            .map_err(|error| format!("{path}: {error}"))?;
            bodies.push(body);
        }

        let count = bodies.len();
        self.checkpoint();
        let mut ids = Vec::with_capacity(count);
        let inputs: std::sync::Arc<[Input]> = [input].into();
        for (index, body) in bodies.into_iter().enumerate() {
            let mut params = serde_json::json!({
                "path": path,
                "index": index,
                "below": below,
                "above": above,
                "plane": plane_word,
                "unit": unit.as_str(),
            });
            if let Some(base) = &name {
                params["name"] = serde_json::json!(base);
            }
            let feature_name = name.as_ref().map(|base| {
                if count == 1 {
                    base.clone()
                } else {
                    format!("{base} ({})", index + 1)
                }
            });
            let mut recipe = Recipe::new(command_id, params);
            recipe.inputs = inputs.clone();
            let id = self.push_feature(recipe, body, feature_name);
            ids.push(id);
        }
        Ok(ids)
    }

    pub(super) fn imported_definition(
        &mut self,
        command: &'static str,
        path: &str,
        source_id: &str,
        name: String,
        body: cadio_model::Body,
        inputs: std::sync::Arc<[Input]>,
    ) -> String {
        let mut recipe = Recipe::new(
            command,
            serde_json::json!({"path": path, "source_id": source_id}),
        );
        recipe.inputs = inputs;
        let id = self.push_feature(recipe, body, Some(name));
        let Some(feature) = self.document.features.last_mut() else {
            return id;
        };
        feature.placement = Placement::default();
        feature.hidden = true;
        id
    }

    /// Read one definition per STEP product and one occurrence per placed instance.
    ///
    /// Keep each definition hidden and let its placed occurrences drive the bill of materials.
    pub fn import_assembly(&mut self, path: &str) -> Result<Vec<Feature>, String> {
        let (input, bytes) = Input::read(path)?;
        let assembly = cadio_exchange::step::parse_assembly(&String::from_utf8_lossy(&bytes))
            .map_err(|error| format!("{path}: {error}"))?;
        if assembly.unit != self.unit() {
            return Err(format!(
                "{path} is in {} and the document is in {}: importing across units needs a \
                 conversion this reader does not have",
                assembly.unit.as_str(),
                self.unit().as_str()
            ));
        }
        if assembly.instances.is_empty() {
            return Err(format!(
                "{path} states no instance, so there is no part to place"
            ));
        }
        self.checkpoint();
        let mut made = Vec::new();
        let mut definitions = std::collections::BTreeMap::new();
        let scope = format!("import:{}", self.document.next_feature);
        let inputs: std::sync::Arc<[Input]> = [input].into();
        for mut instance in assembly.instances {
            links::mount(&mut instance.parents, Default::default(), &scope);
            let def = definitions
                .entry(instance.product_id.clone())
                .or_insert_with(|| {
                    let id = self.imported_definition(
                        "doc.import_assembly",
                        path,
                        &instance.product_id,
                        instance.name,
                        instance.body,
                        inputs.clone(),
                    );
                    if let Some(added) = self.document_feature(&id) {
                        made.push(added.clone());
                    }
                    id
                });
            let at = instance.placement;
            let placed = self.occurrence_inner(
                def,
                Placement::from_degrees(at.x, at.y, at.z, at.spin, at.tilt, at.roll),
                1,
                None,
                false,
                &instance.parents,
            )?;
            made.push(placed.clone());
        }
        Ok(made)
    }
}

pub(super) fn parse_profiles(
    command_id: &str,
    path: &str,
    bytes: &[u8],
    unit: Unit,
) -> Result<Vec<cadio_model::Profile>, String> {
    let text = std::str::from_utf8(bytes).map_err(|e| format!("{path}: {e}"))?;
    match command_id {
        "doc.import_dxf" => cadio_exchange::dxf::read_dxf_str(text)
            .and_then(|drawing| cadio_exchange::dxf::dxf_to_profiles(&drawing, unit))
            .map_err(|error| format!("{path}: {error}")),
        "doc.import_svg" => cadio_exchange::svg::read_svg_str(text)
            .and_then(|drawing| cadio_exchange::svg::svg_to_profiles(&drawing, unit))
            .map_err(|error| format!("{path}: {error}")),
        other => Err(format!("unsupported 2D profile import command `{other}`")),
    }
}

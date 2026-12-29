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
            .chain(self.document.drawing_inputs.values())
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
        self.imported_definition_with_params(
            command,
            serde_json::json!({"path": path, "source_id": source_id}),
            name,
            body,
            inputs,
        )
    }

    fn imported_definition_with_params(
        &mut self,
        command: &'static str,
        params: serde_json::Value,
        name: String,
        body: cadio_model::Body,
        inputs: std::sync::Arc<[Input]>,
    ) -> String {
        let mut recipe = Recipe::new(command, params);
        recipe.inputs = inputs;
        let id = self.push_feature(recipe, body, Some(name));
        let Some(feature) = self.document.features.last_mut() else {
            return id;
        };
        feature.placement = Placement::default();
        feature.hidden = true;
        id
    }

    /// Import a single STEP solid directly from UTF-8 STEP text without filesystem access.
    ///
    /// Used by the browser WebAssembly host for embedded examples and in-memory file uploads.
    pub fn import_step_text_with_report(
        &mut self,
        label: &str,
        text: &str,
    ) -> Result<(Feature, cadio_exchange::StepImportReport), String> {
        let (body, report, imported_pmi) = cadio_exchange::step::parse_step_with_imported_pmi(text)
            .map_err(|error| match error {
                cadio_exchange::StepError::IsAssembly => {
                    format!("{label}: use assembly import to retain placed instances")
                }
                other => format!("{label}: {other}"),
            })?;
        if report.unit != self.unit() {
            return Err(format!(
                "{label} is in {} and the document is in {}: importing across units needs a \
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
        let recipe = Recipe::new(
            "doc.import_step",
            serde_json::json!({ "path": label, "text": text }),
        );
        self.checkpoint();
        let display_name = links::file_label(std::path::Path::new(label));
        let id = self.push_feature(recipe, body, Some(format!("Imported {display_name}")));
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

    /// Import a multi-part STEP assembly directly from UTF-8 STEP text without filesystem access.
    pub fn import_assembly_text(
        &mut self,
        label: &str,
        text: &str,
    ) -> Result<Vec<Feature>, String> {
        let assembly = cadio_exchange::step::parse_assembly(text)
            .map_err(|error| format!("{label}: {error}"))?;
        if assembly.unit != self.unit() {
            return Err(format!(
                "{label} is in {} and the document is in {}: importing across units needs a \
                 conversion this reader does not have",
                assembly.unit.as_str(),
                self.unit().as_str()
            ));
        }
        if assembly.instances.is_empty() {
            return Err(format!(
                "{label} states no instance, so there is no part to place"
            ));
        }
        self.checkpoint();
        let mut made = Vec::new();
        let mut definitions = std::collections::BTreeMap::new();
        let scope = format!("import:{}", self.document.next_feature);
        let inputs: std::sync::Arc<[Input]> = std::sync::Arc::from([]);
        for mut instance in assembly.instances {
            links::mount(&mut instance.parents, Default::default(), &scope);
            let def = definitions
                .entry(instance.product_id.clone())
                .or_insert_with(|| {
                    let id = self.imported_definition_with_params(
                        "doc.import_assembly",
                        serde_json::json!({
                            "path": label,
                            "source_id": &instance.product_id,
                            "text": text,
                        }),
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

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "unit tests fail fast"
)]
mod tests {
    use serde_json::json;

    #[test]
    fn import_drawing_tracks_bytes_in_review_digest_check_imports_and_undo() {
        let dir =
            std::env::temp_dir().join(format!("cadio_drawing_input_review_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");

        let dxf_path = dir.join("sheet.dxf");
        let svg_path = dir.join("detail.svg");
        let empty_cadio = dir.join("empty.cadio");
        let proposal_cadio = dir.join("proposal.cadio");

        let dxf_v1 = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            "0\nLINE\n8\nVISIBLE\n10\n0.0\n20\n0.0\n11\n40.0\n21\n0.0\n",
            "0\nENDSEC\n0\nEOF\n",
        );
        let dxf_v2 = concat!(
            "0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1024\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n",
            "0\nSECTION\n2\nENTITIES\n",
            "0\nLINE\n8\nVISIBLE\n10\n0.0\n20\n0.0\n11\n85.0\n21\n0.0\n",
            "0\nENDSEC\n0\nEOF\n",
        );
        let svg_v1 = r#"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="50mm" viewBox="0 0 50 50"><line x1="0" y1="0" x2="20" y2="0" stroke="black"/></svg>"#;
        let svg_v2 = r#"<svg xmlns="http://www.w3.org/2000/svg" width="50mm" height="50mm" viewBox="0 0 50 50"><line x1="0" y1="0" x2="45" y2="0" stroke="black"/></svg>"#;

        std::fs::write(&dxf_path, dxf_v1).expect("write dxf v1");
        std::fs::write(&svg_path, svg_v1).expect("write svg v1");

        let empty_drv = super::super::driver::Driver::new();
        std::fs::write(
            &empty_cadio,
            super::super::program::save(empty_drv.session()).to_text(),
        )
        .expect("write empty cadio");

        let mut d = super::super::driver::Driver::new();
        let initial_doc = super::super::program::save(d.session());
        let initial_digest = d.session().review_digest(&initial_doc);

        d.call(
            "doc.import_drawing",
            json!({ "path": dxf_path, "sheet_name": "main_dxf" }),
        )
        .expect("import dxf");
        let after_dxf_doc = super::super::program::save(d.session());
        let dxf_v1_digest = d.session().review_digest(&after_dxf_doc);
        assert_ne!(dxf_v1_digest, initial_digest);
        assert!(d.session().check_imports(None).is_ok());

        // Proposal importing the SVG on top of the DXF; write & review against v1 bytes.
        let mut prop_drv = super::super::driver::Driver::new();
        prop_drv
            .call(
                "doc.import_drawing",
                json!({ "path": dxf_path, "sheet_name": "main_dxf" }),
            )
            .expect("proposal dxf");
        prop_drv
            .call(
                "doc.import_drawing",
                json!({ "path": svg_path, "sheet_name": "detail_svg" }),
            )
            .expect("proposal svg");
        std::fs::write(
            &proposal_cadio,
            super::super::program::save(prop_drv.session()).to_text(),
        )
        .expect("write proposal cadio");

        let review = d
            .call("doc.patch", json!({ "path": proposal_cadio }))
            .expect("review proposal")
            .result;
        let accept = json!({
            "path": proposal_cadio,
            "base_digest": review["base_digest"],
            "expected_digest": review["digest"],
            "discard": true
        });

        // Modifying the SVG input on disk between review and apply must reject stale expected_digest.
        std::fs::write(&svg_path, svg_v2).expect("write svg v2");
        let svg_err = d
            .call("doc.apply_patch", accept.clone())
            .expect_err("apply_patch must reject modified SVG input");
        assert!(svg_err.to_string().contains("changed since review"));

        // Restore SVG, then modify the base DXF on disk: check_imports and apply_patch must fail.
        std::fs::write(&svg_path, svg_v1).expect("restore svg v1");
        std::fs::write(&dxf_path, dxf_v2).expect("write dxf v2");
        assert!(d.session().check_imports(None).is_err());
        assert!(d.call("doc.patch", json!({ "path": empty_cadio })).is_err());
        assert!(d.call("doc.apply_patch", accept.clone()).is_err());

        // Undo removes the tracked DXF input and restores review_digest + check_imports.
        d.call("doc.undo", json!({})).expect("undo import_drawing");
        let undone_doc = super::super::program::save(d.session());
        assert_eq!(d.session().review_digest(&undone_doc), initial_digest);
        assert!(d.session().check_imports(None).is_ok());

        // Redo restores the tracked v1 DXF input (still mismatches v2 on disk until v1 restored).
        d.call("doc.redo", json!({})).expect("redo import_drawing");
        assert!(d.session().check_imports(None).is_err());
        std::fs::write(&dxf_path, dxf_v1).expect("restore dxf v1");
        assert!(d.session().check_imports(None).is_ok());
        d.call("doc.apply_patch", accept)
            .expect("apply_patch succeeds once reviewed inputs match");
        assert!(d.session().drawing_sheets().contains_key("detail_svg"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

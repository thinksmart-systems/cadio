//! Visible controls may offer a confirmation. Direct commands keep requiring explicit discard.
use super::*;
impl Workbench {
    /// A fresh launch offers quick actions until the first document or editing task.
    pub fn at_start() -> Self {
        let mut workbench = Self::new();
        workbench.start = true;
        workbench
    }

    /// Check the concrete reader under the caller's policy. A failed import never
    /// replaces the active document or inherits the STEP file as a save target.
    pub(super) fn read_document(
        &self,
        path: &str,
        policy: Option<&Policy>,
    ) -> Result<Session, CommandError> {
        let load = |id: &str| {
            let mut candidate = Session::new();
            let params = json!({"path":path});
            if let Some(policy) = policy {
                let command = self
                    .registry
                    .get(id)
                    .ok_or_else(|| CommandError::UnknownCommand(id.into()))?;
                policy
                    .check_command(&command.params_schema(), &params, id, &candidate)
                    .map_err(refusal)?;
            }
            let result = self
                .registry
                .call(id, params, &mut candidate, &self.command_snapshot());
            Ok(result.map(|_| candidate))
        };
        let file = Path::new(path);
        if !file
            .extension()
            .and_then(|v| v.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("step") || ext.eq_ignore_ascii_case("stp"))
        {
            return load("doc.open")?;
        }
        match load("doc.import_step")? {
            Err(_)
                if matches!(
                    cadio_exchange::read_step(file),
                    Err(cadio_exchange::StepError::IsAssembly)
                ) =>
            {
                load("doc.import_assembly")?
            }
            result => result,
        }
    }

    /// True when the active tab is blank and has no edits, history, active task, or open sketch,
    /// matching desktop `Workbench::open_tab`'s fresh-tab replacement check.
    pub(super) fn active_tab_is_fresh(&self) -> bool {
        let s = self.session();
        s.path().is_none()
            && !s.is_dirty()
            && s.features().is_empty()
            && s.undo_depth() == 0
            && s.redo_depth() == 0
            && s.pending().is_none()
            && self.task.is_none()
            && !self.sketch_open()
            && self.panels().source_draft.is_none()
            && !self.source().rust_dirty
    }

    /// Install a freshly loaded `Session` into the active tab when it is blank, or open a new tab
    /// so any edited document and undo history in the active tab are preserved untouched.
    fn install_opened_session(&mut self, candidate: Session, activate_motor: bool) {
        if self.active_tab_is_fresh() {
            self.dismiss();
            let tab = &mut self.tabs[self.active];
            tab.rebuild = None;
            tab.reports = Default::default();
            tab.session = candidate;
            tab.panels.motor = activate_motor;
            tab.panels.pin_mode = false;
            tab.pin = Default::default();
            tab.document_generation = tab.document_generation.wrapping_add(1);
        } else {
            self.add_tab(candidate);
            self.tabs[self.active].panels.motor = activate_motor;
        }
        if self.session().authored_rust_source().is_some() {
            self.tabs[self.active].source.mode = builtin::SourceMode::Rust;
        }
        self.tabs[self.active].fit_pending = true;
        self.start = false;
        if activate_motor {
            self.select_bore();
        }
        self.fit_open_document();
    }

    /// Load a STEP part or assembly directly from UTF-8 text without touching the host filesystem.
    ///
    /// Runs through recorded registry commands (`doc.import_step` / `doc.import_assembly` with
    /// inline `text`) so `.cadio` downloads retain replayable geometry, and opens a new tab when
    /// the active document is not fresh so unsaved edits are never silently discarded.
    pub(in crate::shell_nsh) fn open_step_text(
        &mut self,
        label: &str,
        text: &str,
    ) -> Result<(), CommandError> {
        let mut candidate = Session::new();
        let params = json!({ "path": label, "text": text });
        let snapshot = self.command_snapshot();
        match self
            .registry
            .call("doc.import_step", params.clone(), &mut candidate, &snapshot)
        {
            Ok(_) => {}
            Err(_)
                if matches!(
                    cadio_exchange::step::parse_step_with_report(text),
                    Err(cadio_exchange::StepError::IsAssembly)
                ) =>
            {
                let mut asm_candidate = Session::new();
                self.registry
                    .call("doc.import_assembly", params, &mut asm_candidate, &snapshot)?;
                candidate = asm_candidate;
            }
            Err(error) => return Err(error),
        }
        let stem = Path::new(label)
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or("Imported STEP");
        candidate.set_name(stem.to_owned());
        self.install_opened_session(candidate, false);
        Ok(())
    }

    /// Load a `.cadio` document from UTF-8 text without touching the host filesystem, preserving
    /// any non-fresh active document in its own tab.
    pub(in crate::shell_nsh) fn open_cadio_text(&mut self, text: &str) -> Result<(), CommandError> {
        let mut candidate = Session::new();
        let snapshot = self.command_snapshot();
        self.registry.call(
            "doc.load_text",
            json!({ "text": text }),
            &mut candidate,
            &snapshot,
        )?;
        let activate_motor =
            self.start && text == include_str!("../../../../../examples/gallery/motor_plate.cadio");
        self.install_opened_session(candidate, activate_motor);
        Ok(())
    }

    /// Evaluate a `.rs` CAD design source from memory without touching the host filesystem,
    /// preserving any non-fresh active document in its own tab.
    pub(in crate::shell_nsh) fn open_rust_text(
        &mut self,
        label: &str,
        source: &str,
    ) -> Result<(), CommandError> {
        let mut candidate = Session::new();
        let snapshot = self.command_snapshot();
        self.registry.call(
            "doc.apply_rust_dsl",
            json!({ "source": source }),
            &mut candidate,
            &snapshot,
        )?;
        if candidate.name().trim().is_empty() || candidate.name() == "Untitled" {
            let stem = Path::new(label)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("Design");
            candidate.set_name(stem.to_owned());
        }
        self.install_opened_session(candidate, false);
        Ok(())
    }

    pub(in crate::shell_nsh) fn document_origin(&self) -> (u64, u64) {
        (
            self.active_tab_id(),
            self.tabs[self.active].document_generation,
        )
    }

    pub(in crate::shell_nsh) fn closing_tab(&self) -> Option<(usize, String)> {
        let id = self.pending_close?;
        self.tabs
            .iter()
            .enumerate()
            .find(|(_, tab)| tab.id == id)
            .map(|(index, tab)| (index, document_tab_title(&tab.session)))
    }
    pub(in crate::shell_nsh) fn press_control(
        &mut self,
        id: &str,
        params: Value,
        policy: Option<&Policy>,
    ) -> Result<CallOutcome, CommandError> {
        let sdk_policy = super::sdk_agent::active_sdk_policy();
        let policy = policy.or(sdk_policy.as_deref());
        if !matches!(id, "ui.escape" | "system.press") {
            self.ribbon_menu = None;
        }
        if policy.is_none()
            && id == "doc.save"
            && params.as_object().is_some_and(|p| p.is_empty())
            && self.session().path().is_none()
        {
            if let Err(reason) = super::super::native_panel::guard_save_panel() {
                self.status = reason.clone();
                return Err(CommandError::Refused(reason));
            }
            let tab = &self.tabs[self.active];
            self.save_picker = Some(SaveTarget {
                tab: tab.id,
                document_generation: tab.document_generation,
            });
            return Ok(done(json!({"choose_path":true})));
        }
        #[cfg(target_arch = "wasm32")]
        if policy.is_none() {
            if let Some(outcome) = super::super::web::try_web_export_command(self, id, &params) {
                let payload = outcome?;
                super::super::web::emit_download(&payload);
                return Ok(done(json!({
                    "download": true,
                    "filename": payload.filename,
                    "mime": payload.mime,
                    "bytes": payload.byte_len,
                })));
            }
            if id == "ui.task"
                && params.get("command").and_then(Value::as_str) == Some("doc.import_step")
            {
                super::super::web::request_browser_open();
                self.status = "Select a .cadio, .step, .stp, or .rs file to open".to_owned();
                return Ok(done(json!({ "choose_file": true })));
            }
        }
        if id == "ui.close_tab" {
            let p: CloseTabParams = parsed(params.clone())?;
            let index = p.index.unwrap_or(self.active);
            if !p.discard
                && let Some(tab) = self
                    .tabs()
                    .tabs
                    .into_iter()
                    .find(|t| t.index == index && t.dirty)
            {
                self.switcher = false;
                self.focus_create = false;
                self.pending_close = Some(tab.id);
                return Ok(done(json!({"confirm":true,"index":index})));
            }
        }
        self.call_with_policy(id, params, policy)
    }

    /// A path chosen for one document can never save a replacement.
    #[cfg(not(target_arch = "wasm32"))]
    pub(in crate::shell_nsh) fn save_at(
        &mut self,
        target: SaveTarget,
        path: &Path,
    ) -> Result<(), CommandError> {
        let index = self
            .tabs
            .iter()
            .position(|tab| tab.id == target.tab)
            .ok_or_else(|| refusal("the document was closed before the save dialog returned"))?;
        if self.tabs[index].document_generation != target.document_generation {
            return Err(refusal(
                "the document was replaced before the save dialog returned",
            ));
        }
        if index == self.active {
            self.call("doc.save", json!({"path":path}))?;
        } else {
            self.registry.call(
                "doc.save",
                json!({"path":path}),
                &mut self.tabs[index].session,
                &UiSnapshot::default(),
            )?;
            self.clear_saved_recovery(target.tab);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn applying_a_program_edit_preserves_the_inspection_view() {
        use crate::session::MaterialPreset;
        use cadio_viewer::Projection;
        let mut w = Workbench::at_start();
        w.resize_viewport(900., 680.);
        let text = include_str!("../../../../../examples/gallery/motor_plate.cadio");
        w.call("doc.load_text", json!({"text":text})).unwrap();
        assert!(w.motor_visible());
        assert!(w.bore_selected());
        assert!(w.session().view().camera().z_up());
        let view = w.session_mut().view_mut();
        view.set_material(MaterialPreset::Slate);
        view.camera_mut().set_projection(Projection::Perspective);
        view.camera_mut().orbit(0.27, -0.32);
        view.camera_mut().dolly(0.7);
        let camera = *view.camera();
        let edit = text.replace("bore = 21", "bore = 23");
        w.call("doc.load_text", json!({"text":edit})).unwrap();
        assert_eq!(w.session().evaluated_parameters()["bore"], 23.);
        assert_eq!(*w.session().view().camera(), camera);
        assert_eq!(w.session().view().material(), MaterialPreset::Slate);
        assert!(w.motor_visible());
    }

    #[test]
    fn save_dialog_keeps_its_originating_tab_and_agent_save_does_not_open_a_dialog() {
        let mut w = Workbench::new();
        w.call("doc.create_body", json!({})).unwrap();
        w.press_control("doc.save", json!({}), None).unwrap();
        let first = w.save_picker.take().expect("document requested a file");
        w.call("ui.new_tab", json!({})).unwrap();
        let path =
            std::env::temp_dir().join(format!("cadio-picker-test-{}.cadio", std::process::id()));
        w.save_at(first, &path).unwrap();
        assert_eq!(w.session().path(), None);
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("doc.create_body")
        );
        std::fs::remove_file(path).unwrap();
        assert!(
            w.press_control("doc.save", json!({}), Some(&Policy::new(vec![])))
                .is_err()
        );
        assert!(w.save_picker.is_none());
    }

    #[test]
    fn save_dialog_cannot_write_a_replacement_document_in_the_same_tab() {
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/gallery/l_bracket.cadio");
        let path =
            std::env::temp_dir().join(format!("cadio-stale-save-{}.cadio", std::process::id()));
        let mut w = Workbench::new();
        w.press_control("doc.save", json!({}), None).unwrap();
        let original = w.save_picker.take().expect("document requested a file");
        let opened = w.open_path(&fixture).unwrap();
        assert_eq!(opened.result["created"], false);
        let saved = w.save_at(original, &path);
        let written = path.exists();
        if written {
            std::fs::remove_file(path).unwrap();
        }
        assert!(saved.is_err());
        assert!(!written);
    }

    #[test]
    fn opening_rust_dsl_file_loads_geometry_populates_source_and_preserves_rs_on_save() {
        let source = "\
use cadio_design::prelude::*;

pub fn block() -> Part {
    Part::new(\"block\")
        .box_(\"body\", 20.0.mm(), 10.0.mm(), 5.0.mm(), 5.0.mm())
        .material(Material::BrushedAluminum)
}
";
        let path =
            std::env::temp_dir().join(format!("cadio-open-rs-test-{}.rs", std::process::id()));
        std::fs::write(&path, source).unwrap();

        let mut w = Workbench::at_start();
        let opened = w.open_path(&path).expect("open .rs file via ui.open_tab");
        assert_eq!(opened.result["created"], false);
        assert!(!w.start);
        assert_eq!(w.session().path(), path.to_str());
        assert_eq!(w.session().authored_rust_source(), Some(source));
        assert_eq!(w.source().mode, builtin::SourceMode::Rust);
        assert_eq!(w.source_display(), source);
        assert!(
            w.session()
                .computed_features()
                .iter()
                .any(|f| f.body.is_some()),
            "evaluated .rs file must produce B-Rep geometry"
        );

        // Direct `doc.open` on the same `.rs` file must also succeed and keep Rust DSL state.
        w.call("doc.open", json!({"path": path, "discard": true}))
            .expect("doc.open on .rs file");
        assert_eq!(w.session().authored_rust_source(), Some(source));
        assert_eq!(w.source().mode, builtin::SourceMode::Rust);

        // Saving an opened `.rs` file must write Rust DSL rather than overwriting with `.cadio`.
        w.call("doc.save", json!({})).expect("doc.save on .rs file");
        let saved = std::fs::read_to_string(&path).unwrap();
        assert_eq!(saved, source);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn opening_invalid_rust_dsl_file_returns_structured_refusal_without_replacing_document() {
        let bad_path =
            std::env::temp_dir().join(format!("cadio-bad-rs-test-{}.rs", std::process::id()));
        std::fs::write(&bad_path, "pub fn broken( -> Part { ??? }").unwrap();

        let mut w = Workbench::new();
        w.call("doc.create_body", json!({})).unwrap();
        let before_features = w.session().features().len();

        let err = w
            .open_path(&bad_path)
            .expect_err("broken .rs file must return a structured error");
        let msg = err.to_string();
        assert!(
            msg.contains("Rust DSL"),
            "expected structured Rust DSL error, got: {msg}"
        );
        assert!(
            !msg.contains("expected a # cadio-document header"),
            "must not fall through to .cadio parser: {msg}"
        );
        assert_eq!(w.session().features().len(), before_features);

        let doc_open_err = w
            .call("doc.open", json!({"path": bad_path, "discard": true}))
            .expect_err("doc.open on broken .rs file must refuse");
        assert!(doc_open_err.to_string().contains("Rust DSL"));

        std::fs::remove_file(bad_path).unwrap();
    }
}

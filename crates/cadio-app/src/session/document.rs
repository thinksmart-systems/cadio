use super::*;

impl Default for Document {
    fn default() -> Self {
        Self {
            id: cadio_model::DocumentId::new("document")
                .unwrap_or_else(|e| panic!("constant document id invalid: {e}")),
            name: "Untitled document".to_owned(),
            layout: None,
            units: Unit::Millimetre,
            source: Source::Fixture,
            features: Vec::new(),
            feature_aliases: std::collections::BTreeMap::new(),
            next_feature: 1,
            parameters: std::collections::BTreeMap::new(),
            bindings: std::collections::BTreeMap::new(),
            configurations: std::collections::BTreeMap::new(),
            active_configuration: None,
            evaluated_parameters: std::collections::BTreeMap::new(),
            evaluated_bindings: std::collections::BTreeMap::new(),
            authored_rust_source: None,
            ast_bindings: None,
            declared_params: Vec::new(),
            mates: Vec::new(),
            solved_mates: None,
            base_placements: std::collections::BTreeMap::new(),
            subassemblies: Vec::new(),
            title_block: cadio_kernel::hlr::TitleBlock::default(),
            drawing_sheets: std::collections::BTreeMap::new(),
            drawing_inputs: std::collections::BTreeMap::new(),
            custom_features: Vec::new(),
            entity_materials: std::collections::BTreeMap::new(),
            weld_callouts: Vec::new(),
            weld_butt_ends: std::collections::BTreeMap::new(),
            sheet_metals: std::collections::BTreeMap::new(),
            sketches_3d: std::collections::BTreeMap::new(),
            pmi: cadio_model::PmiModel::default(),
            cam_toolpaths: std::collections::BTreeMap::new(),
            cam_toolpath_sources: std::collections::BTreeMap::new(),
        }
    }
}

impl Session {
    pub fn new() -> Self {
        Self {
            primitives: Default::default(),
            document: Document::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            stop_requested: false,
            agent_requested: None,
            scene_cache: std::cell::RefCell::new(None),
            streaming_cache: std::cell::RefCell::new(None),
            mass_cache: mass::BodyMassCache::default(),
            clash_cache: std::cell::RefCell::new(None),
            clash_eval: None,
            revision: 0,
            dirty: false,
            view: ViewState::default(),
            pending: None,
            rollback: 0,
            program: Vec::new(),
            recording: true,
            path: None,
            design: None,
            trusted_design_builders: std::collections::BTreeMap::new(),
            custom_feature_registry: cadio_design::CustomFeatureRegistry::with_builtins(),
            plugin_host: crate::plugins::CustomFeaturePluginHost::with_defaults(),
            design_reveal: None,
            design_history: Vec::new(),
            design_replay_note: None,
            expected_id: None,
            statement_record: false,
            defer_mate_solve: false,
            deferred_mates_pending: false,
            beside: None,
            brep_scope: brep_scope::BRepScope::default(),
            rebuild_cache: rebuild_cache::IncrementalRebuildCache::default(),
            last_dirty_body_rebuild: None,
            location: Default::default(),
            editing: false,
            edit_snapshot: false,
            edit_dirty: false,
        }
    }

    /// Whether `(dir, builder)` has been explicitly trusted to execute in this session.
    pub fn is_design_builder_trusted(&self, dir: &std::path::Path, builder: &str) -> bool {
        let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_design_builders
            .get(&key)
            .is_some_and(|trusted| trusted == builder)
    }

    /// Record explicit user/caller trust for running `builder` in `dir`.
    pub fn trust_design_builder(&mut self, dir: &std::path::Path, builder: String) {
        let key = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        self.trusted_design_builders.insert(key, builder);
    }

    /// Carry trusted design builders forward when a session is replaced on project reload.
    pub fn inherit_trusted_design_builders(&mut self, from: &Session) {
        self.trusted_design_builders
            .extend(from.trusted_design_builders.clone());
    }

    /// Read-only access to the session's persistent `BRepScope`.
    pub fn brep_scope(&self) -> &brep_scope::BRepScope {
        &self.brep_scope
    }

    /// The folder this document's relative external links resolve against, when it is not simply
    /// the folder the document was saved into.
    pub fn link_root(&self) -> Option<std::path::PathBuf> {
        self.location.project.clone()
    }

    /// The folder this document's own relative links resolve in: the folder it lives in, or the
    /// one a caller named for a document that has not been saved yet.
    pub fn link_base(&self) -> Option<std::path::PathBuf> {
        if let Some(base) = &self.location.base {
            return Some(base.clone());
        }
        if let Some(path) = self.path() {
            let path = std::path::Path::new(path);
            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
            {
                return Some(parent.to_path_buf());
            }
        }
        self.location.project.clone()
    }

    /// Read this document's own relative links in `base` until it is saved somewhere.
    pub fn set_link_base(&mut self, base: Option<std::path::PathBuf>) {
        self.location.base = base;
    }

    /// Allow links to read anywhere inside `root`, which is the project this document is one file
    /// of. A sub-assembly beside its parts needs it; a document linked from outside a project
    /// without one may only read its own folder.
    pub fn set_link_root(&mut self, root: Option<std::path::PathBuf>) {
        self.location.project = root;
    }

    /// Seed pre-edit topological signatures and prior rebind audit records from an earlier
    /// [`brep_scope::BRepScope`] before replaying a document.
    pub fn seed_prior_scope(&mut self, prior: &brep_scope::BRepScope) {
        self.brep_scope.seed_prior_scope(prior);
        for record in prior.rebinds() {
            self.brep_scope.record_rebind(record.clone());
        }
    }

    /// Seed persisted geometric signature anchors into [`brep_scope::BRepScope`] before replay.
    pub fn seed_signature_anchors(&mut self, anchors: &[cadio_model::SignatureAnchor]) {
        self.brep_scope.seed_anchors(anchors);
    }

    /// Resolve a prior `origin_id` on `feature` onto currently live entity IDs via `BRepScope`.
    pub fn resolve_brep_entity(
        &self,
        feature: &str,
        origin_id: u64,
    ) -> Result<(Vec<u64>, &'static str), String> {
        let feat = self
            .document
            .features
            .iter()
            .find(|f| f.id == feature)
            .ok_or_else(|| format!("unknown feature `{feature}`"))?;
        let body = feat
            .body
            .as_ref()
            .ok_or_else(|| format!("feature `{feature}` has no B-Rep body"))?;
        let (ids, method) =
            self.brep_scope
                .resolve_entity(feature, cadio_model::EntityId::new(origin_id), body);
        Ok((ids.into_iter().map(|id| id.value()).collect(), method))
    }

    /// The authored history, in order.
    pub fn program(&self) -> &[cadio_model::Record] {
        &self.program
    }

    /// Where the document lives on disk, once it has been saved or opened.
    pub fn path(&self) -> Option<&str> {
        self.path.as_deref()
    }

    pub fn set_path(&mut self, path: Option<String>) {
        self.path = path;
    }

    /// Replace the authored history, used when a document is opened: replay
    /// rebuilds the model, and the program it came from is then the history the
    /// next save writes.
    pub fn set_program(&mut self, program: Vec<cadio_model::Record>) {
        self.program = program;
    }

    /// A copy of this session with the same document, for a caller that must ask
    /// a command a read-only question without taking the session away from the
    /// interface.
    pub fn clone_document(&self) -> Session {
        let mut copy = Session::new();
        copy.document = self.document.clone();
        copy.program = self.program.clone();
        copy.rollback = self.rollback;
        copy.revision = self.revision;
        copy.path = self.path.clone();
        copy.location = self.location.clone();
        copy.custom_feature_registry = self.custom_feature_registry.clone();
        copy.plugin_host = self.plugin_host.clone();
        copy.brep_scope = self.brep_scope.clone();
        copy.mass_cache = self.mass_cache.clone_live();
        copy.recording = false;
        copy
    }

    fn apply_document_state(
        &mut self,
        document: Document,
        program: Vec<cadio_model::Record>,
        brep_scope: brep_scope::BRepScope,
    ) {
        self.checkpoint();
        self.document = document;
        self.program = program;
        self.pending = None;
        self.rollback = self.document.features.len();
        self.brep_scope = brep_scope;
        self.prune_stale_view_refs();
        *self.scene_cache.borrow_mut() = None;
        self.invalidate_streaming_cache();
        self.mass_cache.prune();
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Adopt another session's document as one undo step.
    ///
    /// Re-running a program replaces the model in full.
    pub fn replace_with(&mut self, other: Session) {
        self.primitives = other.primitives;
        self.mass_cache.adopt(&other.mass_cache);
        self.apply_document_state(other.document, other.program, other.brep_scope);
    }

    /// Adopt a changed background result as one undoable edit.
    pub fn apply_evaluated(&mut self, evaluated: rebuild::EvaluatedDocument) {
        if evaluated.matches(self) {
            return;
        }
        let document = Document {
            id: evaluated.id,
            name: evaluated.name,
            layout: evaluated.layout,
            units: evaluated.units,
            source: evaluated.source,
            features: evaluated.features,
            feature_aliases: evaluated.feature_aliases,
            next_feature: evaluated.next_feature,
            parameters: evaluated.parameters,
            bindings: evaluated.bindings,
            configurations: evaluated.configurations,
            active_configuration: evaluated.active_configuration,
            evaluated_parameters: evaluated.evaluated_parameters,
            evaluated_bindings: evaluated.evaluated_bindings,
            authored_rust_source: None,
            ast_bindings: None,
            declared_params: Vec::new(),
            mates: evaluated.mate_state.mates,
            solved_mates: evaluated.mate_state.solved_mates,
            base_placements: evaluated.mate_state.base_placements,
            subassemblies: self.document.subassemblies.clone(),
            title_block: self.document.title_block.clone(),
            drawing_sheets: evaluated.drawing_sheets,
            drawing_inputs: evaluated.drawing_inputs,
            custom_features: evaluated.custom_features,
            entity_materials: evaluated.entity_materials,
            weld_callouts: evaluated.weld_callouts,
            weld_butt_ends: evaluated.weld_butt_ends,
            sheet_metals: evaluated.sheet_metals,
            sketches_3d: evaluated.sketches_3d,
            pmi: evaluated.pmi,
            cam_toolpaths: evaluated.cam_toolpaths,
            cam_toolpath_sources: evaluated.cam_toolpath_sources,
        };
        self.apply_document_state(document, evaluated.program, *evaluated.brep_scope);
    }

    pub(super) fn prune_stale_view_refs(&mut self) {
        let stale: Vec<cadio_viewer::EntityId> = self
            .view
            .selection()
            .picks()
            .iter()
            .map(|pick| pick.entity.clone())
            .filter(|entity| {
                !self
                    .document
                    .features
                    .iter()
                    .any(|feature| feature.id == entity.to_string())
            })
            .collect();
        for entity in stale {
            self.view.selection_mut().forget(&entity);
        }
        if let Some(isolated) = self.view.isolated.as_deref()
            && !self
                .document
                .features
                .iter()
                .any(|feature| feature.id == isolated)
        {
            self.view.isolated = None;
        }
    }

    /// Start a new, empty document.
    pub fn new_document(&mut self) {
        self.new_document_in(Unit::Millimetre);
    }

    /// Start a new document written in `units`.
    pub fn new_document_in(&mut self, units: Unit) {
        self.document = Document {
            units,
            ..Document::default()
        };
        self.undo.clear();
        self.redo.clear();
        self.pending = None;
        self.rollback = 0;
        self.program.clear();
        self.brep_scope.clear();
        self.rebuild_cache.clear();
        self.path = None;
        self.revision = 0;
        self.dirty = false;
        self.view = ViewState::default();
        *self.scene_cache.borrow_mut() = None;
        *self.streaming_cache.borrow_mut() = None;
        self.mass_cache.prune();
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Mark the document as saved somewhere.
    ///
    /// The folder travels with the path: relative external links resolve beside the file, so a
    /// document that has just been saved links its neighbours from then on.
    pub fn mark_saved(&mut self, path: String) {
        self.path = Some(path);
        self.location.base = None;
        self.dirty = false;
    }

    /// Stop or resume recording the program and undo steps. Replay disables both.
    pub fn set_recording(&mut self, recording: bool) {
        self.recording = recording;
    }

    /// Append what a recorded command was asked for and what it created.
    ///
    /// Called from the one dispatch path, so no command can change the document
    /// without appearing in the history.
    pub fn record(
        &mut self,
        command: &str,
        params: serde_json::Value,
        result: &serde_json::Value,
        created: Vec<String>,
    ) {
        if !self.recording {
            return;
        }
        let id = format!("h{}", self.program.len() + 1);
        let mut record = self.authored_record(id, command, params, &created);
        if !created.is_empty() {
            record.resolved.insert("created".to_owned(), created);
        }
        for kind in ["created", "deleted"] {
            if let Some(value) = result.get(kind) {
                let mut identities: Vec<String> = match value {
                    serde_json::Value::String(one) => vec![one.clone()],
                    serde_json::Value::Array(all) => all
                        .iter()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect(),
                    _ => Vec::new(),
                };
                if !identities.is_empty() {
                    record
                        .resolved
                        .insert(kind.to_owned(), std::mem::take(&mut identities));
                }
            }
        }
        // The entity the command acted on: named in its parameters, or chosen by
        // the command itself and reported in the result. A record that names only
        // what it created cannot say what it edited.
        if !record.resolved.contains_key("target") {
            let acted_on = record
                .params
                .get("id")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
                .or_else(|| {
                    result
                        .get("id")
                        .and_then(|value| value.as_str())
                        .map(str::to_owned)
                });
            if let Some(id) = acted_on {
                record.resolved.insert("target".to_owned(), vec![id]);
            }
        }
        self.record_cut_faces(&mut record);
        self.program.push(record);
    }

    pub fn name(&self) -> &str {
        &self.document.name
    }

    /// The name the document is saved under. Set when one is opened, so the
    /// window and the file agree about what it is called.
    pub fn set_name(&mut self, name: String) {
        self.document.name = name;
    }

    /// What the document's bodies came from.
    ///
    /// Computed from the features rather than stored, so it cannot drift from what
    /// the viewport is actually drawing.
    pub fn source(&self) -> Source {
        let drawn: Vec<&Feature> = self
            .document
            .features
            .iter()
            .filter(|feature| feature.geometry)
            .collect();
        let kernel = drawn
            .iter()
            .filter(|feature| feature.body.is_some())
            .count();
        if drawn.is_empty() {
            Source::Empty
        } else if kernel == 0 {
            Source::Fixture
        } else if kernel == drawn.len() {
            Source::Kernel
        } else {
            Source::Mixed
        }
    }

    pub fn features(&self) -> &[Feature] {
        &self.document.features
    }

    /// The features the model is currently built from: everything up to the
    /// rollback bar. A clamped read, so undo cannot leave the bar past the end.
    /// One feature by identity, computed or not.
    pub fn document_feature(&self, id: &str) -> Option<&Feature> {
        self.document
            .features
            .iter()
            .find(|feature| feature.id == id)
    }

    pub fn computed_features(&self) -> &[Feature] {
        &self.document.features[..self.rollback.min(self.document.features.len())]
    }

    /// How many features are computed, and how many the document holds.
    pub fn rollback(&self) -> usize {
        self.rollback.min(self.document.features.len())
    }

    /// Move the rollback bar. `index` counts the features to keep, so `0` is an
    /// empty model and `features().len()` is the whole one.
    pub fn set_rollback(&mut self, index: usize) -> bool {
        if index > self.document.features.len() || index == self.rollback() {
            return false;
        }
        self.rollback = index;
        if !self.document.mates.is_empty() {
            self.resolve_mates();
        }
        self.invalidate_streaming_cache();
        // A pick of a hidden body addresses geometry that is no longer there.
        if !self.view.selection().picks().is_empty() {
            let stale: Vec<cadio_viewer::EntityId> = if self.large_assembly_streaming_active() {
                self.view
                    .selection()
                    .picks()
                    .iter()
                    .map(|pick| pick.entity.clone())
                    .filter(|entity| !self.streaming_has_entity(entity.as_str()))
                    .collect()
            } else {
                let shown: Vec<cadio_viewer::EntityId> = self
                    .scene()
                    .iter()
                    .map(|entity| entity.id.clone())
                    .collect();
                self.view
                    .selection()
                    .picks()
                    .iter()
                    .map(|pick| pick.entity.clone())
                    .filter(|entity| !shown.contains(entity))
                    .collect()
            };
            for entity in stale {
                self.view.selection_mut().forget(&entity);
            }
        }
        true
    }

    /// Ask the agent channel to stop before its next command.
    pub fn request_stop(&mut self) {
        self.stop_requested = true;
    }

    /// Take the stop, if one was asked for: reading it is the same act as honouring it.
    pub fn take_stop(&mut self) -> bool {
        std::mem::take(&mut self.stop_requested)
    }

    /// Ask the window to open or close its agent channel.
    pub fn request_agent(&mut self, listen: bool) {
        self.agent_requested = Some(listen);
    }

    pub fn take_agent_request(&mut self) -> Option<bool> {
        self.agent_requested.take()
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn undo_depth(&self) -> usize {
        self.undo.len()
    }

    pub fn redo_depth(&self) -> usize {
        self.redo.len()
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Open an edit group: everything until [`Session::end_edit`] is one undo
    /// step. Dragging a value is a single change however many steps the pointer
    /// takes, so the history says what a person did, not what the mouse did.
    pub fn begin_edit(&mut self) {
        self.editing = true;
        self.edit_snapshot = false;
        self.edit_dirty = false;
    }

    /// Close the group, keeping exactly one undo step if anything changed and
    /// none if the drag came back to where it started.
    pub fn end_edit(&mut self) {
        if !self.editing {
            return;
        }
        self.editing = false;
        if self.edit_dirty {
            self.dirty = true;
            self.revision += 1;
        } else if self.edit_snapshot {
            self.undo.pop();
        }
        self.edit_snapshot = false;
        self.edit_dirty = false;
    }

    pub(super) fn invalidate_scene_cache(&mut self) {
        if let Some(cache) = self.scene_cache.borrow_mut().as_mut() {
            cache.mark_stale();
        }
        self.invalidate_streaming_cache();
        *self.clash_cache.borrow_mut() = None;
    }

    pub(super) fn invalidate_caches(&mut self) {
        if let Some(cache) = self.scene_cache.borrow_mut().as_mut() {
            cache.mark_stale();
        }
        self.invalidate_streaming_cache();
        *self.clash_cache.borrow_mut() = None;
        self.clash_eval = None;
    }

    /// Collapse the most recent intermediate undo snapshot so two consecutive recorded
    /// commands (such as `doc.create_profile` + `doc.set_constraints`) undo/redo as one step
    /// while preserving all document program records and monotonic `revision`.
    pub fn coalesce_last_undo_step(&mut self) -> bool {
        if self.undo.len() < 2 {
            return false;
        }
        self.undo.pop();
        true
    }

    /// Persisted per-entity material assignments stored in the document.
    pub fn entity_materials(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.entity_materials
    }

    /// Assign (or clear with `None`) a persisted material for a specific entity id.
    /// Records an undo checkpoint and marks the document dirty when the map changes.
    pub fn set_entity_material(&mut self, entity: String, material: Option<String>) -> bool {
        match material {
            Some(mat) => {
                if self.document.entity_materials.get(&entity) == Some(&mat) {
                    return false;
                }
                self.checkpoint_preserving_authored_source();
                self.document.entity_materials.insert(entity, mat);
                true
            }
            None => {
                if !self.document.entity_materials.contains_key(&entity) {
                    return false;
                }
                self.checkpoint_preserving_authored_source();
                self.document.entity_materials.remove(&entity);
                true
            }
        }
    }

    pub(super) fn set_entity_materials_from_document(
        &mut self,
        materials: std::collections::BTreeMap<String, String>,
    ) {
        self.document.entity_materials = materials;
    }
}

use super::*;
use cadio_model::Record;
use cadio_model::commands::recipe::{CUT_HOLE, SET_PARAMS, UNION_ROD, recipe_writes};

use std::collections::BTreeSet;

/// References read by the plane and direction resolvers. An explicit
/// coordinate frame carries numbers directly and contributes no datum ID.
fn datum_references<'a>(
    command: &str,
    params: &'a serde_json::Value,
    replaced: Option<&BTreeSet<&str>>,
) -> impl Iterator<Item = &'a str> {
    let frame = command != cadio_model::commands::SWEEP || projection::sweep_uses_frame(params);
    [
        "plane",
        "axis",
        "neutral_plane",
        "pull_direction",
        "start_tangent",
        "end_tangent",
    ]
    .into_iter()
    .filter(move |key| {
        (frame || *key != "plane") && !replaced.is_some_and(|keys| keys.contains(key))
    })
    .filter_map(|key| params.get(key)?.as_str())
    .chain(
        params["sections"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|section| section.get("plane")?.as_str()),
    )
    .chain(
        params["source"]["params"]["plane"]
            .as_str()
            .filter(move |_| frame && params["plane"].is_null()),
    )
}

fn arc_segment(fields: &serde_json::Value, path: &str) -> Option<usize> {
    let (index, _) = path.strip_prefix("arcs[")?.split_once(']')?;
    let arc = &fields["arcs"][index.parse::<usize>().ok()?];
    usize::try_from(arc["after"].as_u64()?).ok()
}

/// A section consumes the sketch, including edits to the outline, but never
/// its extrusion depths or subsequent solid finishing operations.
fn outline_input(command: &str, field: &str) -> bool {
    use cadio_model::commands::{CREATE_BODY, CREATE_PROFILE, DIMENSION};
    match command {
        CREATE_BODY => matches!(field, "width" | "height"),
        CREATE_PROFILE => !matches!(field, "above" | "below"),
        "doc.create_cylinder" => field == "radius",
        "doc.create_slot" => matches!(field, "length" | "width"),
        DIMENSION | "doc.set_constraints" | "doc.set_arc" => true,
        _ => false,
    }
}

fn recipe_edit(record: &Record) -> Option<&serde_json::Value> {
    match record.command.as_str() {
        SET_PARAMS => record.params.get("params"),
        CUT_HOLE | UNION_ROD => Some(&record.params),
        _ => None,
    }
}

pub(super) fn input_origin<'a>(program: &'a [Record], id: &str) -> Option<(usize, &'a Record)> {
    program.iter().enumerate().rev().find(|(_, record)| {
        record.id == id
            || record
                .resolved
                .get("created")
                .is_some_and(|ids| ids.iter().any(|v| v == id))
    })
}

impl Session {
    /// Reconstruct only the authored fields used for input tracing. A section
    /// or a stop can outlive its source and later edits to the source recipe.
    pub(super) fn input_recipe_at<'a>(
        &'a self,
        program: &[Record],
        id: &str,
    ) -> Option<std::borrow::Cow<'a, Recipe>> {
        use cadio_model::commands::{OCCURRENCE, PATTERN_CIRCULAR, PATTERN_LINEAR};
        use std::borrow::Cow;
        if program.len() == self.program().len() {
            return self
                .document_feature(id)?
                .recipe
                .as_ref()
                .map(Cow::Borrowed);
        }
        let (start, created) = input_origin(program, id)?;
        let command = match created.command.as_str() {
            PATTERN_CIRCULAR | PATTERN_LINEAR => OCCURRENCE,
            other => other,
        };
        let mut recipe = Recipe::new(command, created.params.clone());
        for record in &program[start + 1..] {
            if let Some(fields) = recipe_edit(record)
                && self.parameter_owners(record).any(|owner| owner == id)
            {
                cadio_model::commands::recipe::apply_recipe_edit(
                    &record.command,
                    &mut recipe.params,
                    fields,
                )
                .ok()?;
            }
        }
        Some(Cow::Owned(recipe))
    }

    /// Each projected vertex reads its source until it is released. A link-only
    /// edit keeps the previous coordinates at that edit's revision. Writing a
    /// new point list replaces all free coordinates, including released ones.
    pub(super) fn projected_inputs_at(
        &self,
        program: &[Record],
        id: &str,
    ) -> Option<Vec<(usize, String)>> {
        use cadio_model::commands::CREATE_PROFILE;
        use cadio_model::sketch::ProfileProjection;
        let mut reads = Vec::new();
        let mut claimed = BTreeSet::new();
        let mut revision = program.len();
        let mut points_written = false;
        for (index, record) in program.iter().enumerate().rev() {
            let fields = match record.command.as_str() {
                CREATE_PROFILE => &record.params,
                SET_PARAMS => recipe_edit(record)?,
                _ => continue,
            };
            if !self.parameter_owners(record).any(|owner| owner == id) {
                continue;
            }
            points_written |= fields.get("points").is_some();
            if let Some(links) = fields.get("projections") {
                for link in serde_json::from_value::<Vec<ProfileProjection>>(links.clone()).ok()? {
                    for vertex in link.vertices.into_iter().flatten() {
                        if claimed.insert(vertex) {
                            reads.push((revision, link.entity.clone()));
                        }
                    }
                }
                if points_written {
                    break;
                }
                revision = index;
            }
            if record.command == CREATE_PROFILE {
                break;
            }
        }
        Some(reads)
    }

    /// Actual placed operands and the leaf shapes they use have distinct inputs.
    pub(super) fn named_body_inputs(
        &self,
        program: &[Record],
        shapes: &BTreeSet<String>,
        profiles: &BTreeMap<String, bool>,
        placements: BTreeSet<(String, bool)>,
        mut read_pose: impl FnMut(usize, (String, bool)),
    ) -> Option<BTreeSet<String>> {
        use cadio_model::commands::{
            DATUM_AXIS, DATUM_PLANE, FILLET, FilletParams, MATE, OCCURRENCE, PATTERN_CIRCULAR,
            PATTERN_LINEAR, SET_MATE_VALUE,
        };
        let (mut bases, mut mates) = (BTreeMap::new(), BTreeMap::new());
        self.placement_inputs(program, placements, &mut bases, &mut mates)?;
        let mut by_record = BTreeMap::<_, Vec<_>>::new();
        for (target, expr) in self.bindings() {
            let (id, field) = cadio_model::parse_binding_target(target)?;
            by_record
                .entry(id)
                .or_default()
                .push((field, expr.as_str()));
        }
        let mut replaced = BTreeMap::<_, BTreeSet<_>>::new();
        let mut rounds = BTreeSet::new();
        let mut edited_arcs = BTreeSet::new();
        let mut datums = BTreeSet::new();
        let mut updated = BTreeMap::new();
        let mut expressions = Vec::new();
        // Walk backwards so a later edit wins even if it is a literal.
        for (at, record) in program.iter().enumerate().rev() {
            let mut bindings = by_record.remove(record.id.as_str()).unwrap_or_default();
            let target = record.params.get("id").and_then(serde_json::Value::as_str);
            let command = record.command.as_str();
            let relevant = match command {
                // On crossing a rename, references made under the newer name
                // already identify this datum. Earlier consumers still see the old name.
                "doc.rename_feature" => {
                    let name = record.params["name"].as_str()?.trim();
                    if datums.contains(name)
                        && let Some(id) = target
                            .or_else(|| record.resolved.get("target")?.first().map(String::as_str))
                        && let Some((_, created)) = input_origin(program, id)
                        && matches!(created.command.as_str(), DATUM_PLANE | DATUM_AXIS)
                    {
                        datums.remove(name);
                        datums.insert(id);
                    }
                    continue;
                }
                DATUM_PLANE | DATUM_AXIS => {
                    let id = record
                        .resolved
                        .get("created")
                        .and_then(|ids| ids.first())
                        .unwrap_or(&record.id);
                    let name = m4::datum_name(command, id, record.params["name"].as_str());
                    let by_name = datums.remove(name.as_str());
                    datums.remove(id.as_str()) || by_name
                }
                FILLET | "doc.fillet_four" => {
                    // A general blend consumes the current body. Editing a
                    // stored round replaces that finish, including at R0.
                    let Some(id) = target.filter(|id| shapes.contains(*id)) else {
                        continue;
                    };
                    let additive = command == FILLET
                        && serde_json::from_value::<FilletParams>(record.params.clone())
                            .ok()?
                            .requires_general_blend();
                    additive || rounds.insert((id, command))
                }
                SET_MATE_VALUE => {
                    updated.entry(target?).or_insert(bindings);
                    continue;
                }
                MATE => {
                    let id = target?;
                    let Some(position) = mates.remove(id) else {
                        continue;
                    };
                    // Scalar edits keep both anchors. An orientation-only path
                    // reads rotations but neither origins nor linear offsets.
                    if !position {
                        bindings.retain(|(field, _)| {
                            !field.contains(".origin[")
                                && !field.starts_with("kind.offset")
                                && *field != "kind.value"
                        });
                    }
                    if let Some(latest) = updated.remove(id) {
                        bindings.retain(|(field, _)| !field.starts_with("kind."));
                        if position
                            || matches!(
                                record.params["kind"]["kind"].as_str(),
                                Some("angle" | "revolute")
                            )
                        {
                            bindings.extend(latest);
                        }
                    }
                    true
                }
                "doc.place" | OCCURRENCE => {
                    let mut owners = self.parameter_owners(record);
                    let Some(position) = owners.find_map(|id| bases.remove(id)) else {
                        continue;
                    };
                    if !position {
                        bindings.retain(|(field, _)| matches!(*field, "spin" | "tilt" | "roll"));
                    }
                    true
                }
                PATTERN_LINEAR | PATTERN_CIRCULAR => {
                    // A pattern places several members. Only ones still driven by
                    // this record contribute. At index zero the step is zero.
                    let mut last = None;
                    let mut position = false;
                    for (index, id) in record
                        .resolved
                        .get("created")
                        .into_iter()
                        .flatten()
                        .enumerate()
                    {
                        if let Some(placed) = bases.remove(id) {
                            position |= placed;
                            last = Some(index);
                        }
                    }
                    let Some(index) = last else { continue };
                    if !position {
                        bindings.retain(|(field, _)| {
                            command == PATTERN_CIRCULAR
                                && index != 0
                                && !field.starts_with("origin[")
                        });
                    } else if index == 0 {
                        bindings.retain(|(field, _)| field.starts_with("offset["));
                    }
                    // As in occurrence_source, only a bare part donates its
                    // placement here. Nested instances already carry their pose.
                    let seed =
                        self.resolve_feature_alias(record.params.get("definition")?.as_str()?);
                    if self.input_recipe_at(&program[..at], seed)?.command != OCCURRENCE {
                        read_pose(at, (seed.to_owned(), position));
                    }
                    true
                }
                _ => {
                    let Some(id) = self
                        .parameter_owners(record)
                        .find(|id| shapes.contains(*id) || profiles.contains_key(*id))
                    else {
                        continue;
                    };
                    let edit = recipe_edit(record);
                    let fields = edit.unwrap_or(&record.params);
                    let edited = replaced.entry(id).or_default();
                    // A dimension rewrites the outline and its free size.
                    if command == cadio_model::commands::DIMENSION
                        && ["points", "arcs", "dimensions", "width", "height"]
                            .iter()
                            .all(|key| edited.contains(key))
                    {
                        continue;
                    }
                    // set_arc replaces one segment, even when the replacement
                    // has no binding. The array order changes on each edit.
                    if command == "doc.set_arc" {
                        if edited.contains("arcs") {
                            continue;
                        }
                        let outline = &self.input_recipe_at(program, id)?.params;
                        let point = |key: &str| serde_json::from_value(fields[key].clone()).ok();
                        if let Some(after) = cadio_model::sketch::outline_segment(
                            &Self::pairs_of(outline.get("points")),
                            point("from")?,
                            point("to")?,
                        ) && !edited_arcs.insert((id, after))
                        {
                            continue;
                        }
                    }
                    let profile = !shapes.contains(id);
                    if profile && profiles.get(id) == Some(&false) {
                        edited.extend(["plane", "at"]);
                    }
                    let source;
                    let recipe = if command == SET_PARAMS && profile {
                        source = self.input_recipe_at(program, id)?;
                        source.command.as_str()
                    } else {
                        command
                    };
                    bindings.retain(|(path, _)| {
                        let path = path.strip_prefix("params.").unwrap_or(path);
                        if command == cadio_model::commands::SWEEP
                            && let Some(field) = path.strip_prefix("source.params.")
                        {
                            if field == "at" {
                                return fields["plane"].is_null()
                                    && projection::sweep_uses_frame(fields);
                            }
                            let key = field.split(['.', '[']).next().unwrap_or(field);
                            return outline_input(
                                fields["source"]["command"].as_str().unwrap_or_default(),
                                key,
                            );
                        }
                        let key = path.split(['.', '[']).next().unwrap_or(path);
                        if let Some(after) = arc_segment(fields, path)
                            && edited_arcs.contains(&(id, after))
                        {
                            return false;
                        }
                        !edited.contains(key) && (!profile || outline_input(recipe, key))
                    });
                    datums.extend(datum_references(command, fields, Some(edited)));
                    if edit.is_some() {
                        edited.extend(
                            recipe_writes(command, fields.as_object()?)
                                .into_iter()
                                .map(|(key, _)| key),
                        );
                    }
                    // Both edit commands can replace the complete constraint list.
                    // For set_params it sits alongside the nested recipe fields.
                    if record.params["constraints"].is_array() {
                        edited.insert("constraints");
                    }
                    true
                }
            };
            if relevant {
                if matches!(command, DATUM_PLANE | DATUM_AXIS) {
                    datums.extend(datum_references(command, &record.params, None));
                }
                expressions.extend(bindings.into_iter().map(|(_, expr)| expr));
            }
        }
        self.active_named_inputs(expressions)
    }

    fn active_named_inputs<'a>(
        &'a self,
        mut expressions: Vec<&'a str>,
    ) -> Option<BTreeSet<String>> {
        let overrides = self
            .active_configuration()
            .and_then(|n| self.configurations().get(n));
        let mut inputs = BTreeSet::new();
        while let Some(expr) = expressions.pop() {
            for name in cadio_model::referenced_identifiers(expr).ok()? {
                let Some(base) = self.parameters().get(&name) else {
                    continue;
                };
                let overridden = overrides.is_some_and(|cfg| cfg.parameters.contains_key(&name));
                if inputs.insert(name) && !overridden {
                    expressions.push(base);
                }
            }
        }
        Some(inputs)
    }

    /// Named parameter expressions declared on this document.
    pub fn parameters(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.parameters
    }

    /// Binding expressions (`<record_id>.<field_path> -> <expr>`) on this document.
    pub fn bindings(&self) -> &std::collections::BTreeMap<String, String> {
        &self.document.bindings
    }

    /// Cached evaluated scalar values for all declared parameters.
    pub fn evaluated_parameters(&self) -> &std::collections::BTreeMap<String, f64> {
        &self.document.evaluated_parameters
    }

    /// Cached evaluated scalar values for all active bindings.
    pub fn evaluated_bindings(&self) -> &std::collections::BTreeMap<String, f64> {
        &self.document.evaluated_bindings
    }

    pub(crate) fn set_parameter_state(
        &mut self,
        parameters: std::collections::BTreeMap<String, String>,
        bindings: std::collections::BTreeMap<String, String>,
        evaluated_parameters: std::collections::BTreeMap<String, f64>,
        evaluated_bindings: std::collections::BTreeMap<String, f64>,
    ) {
        self.document.parameters = parameters;
        self.document.bindings = bindings;
        self.document.evaluated_parameters = evaluated_parameters;
        self.document.evaluated_bindings = evaluated_bindings;
    }

    /// Named parameter configurations declared on this document.
    pub fn configurations(
        &self,
    ) -> &std::collections::BTreeMap<String, cadio_model::Configuration> {
        &self.document.configurations
    }

    /// Active configuration name whose parameter overrides apply during evaluation, if any.
    pub fn active_configuration(&self) -> Option<&str> {
        self.document.active_configuration.as_deref()
    }

    pub(crate) fn set_configuration_state(
        &mut self,
        configurations: std::collections::BTreeMap<String, cadio_model::Configuration>,
        active_configuration: Option<String>,
    ) {
        self.document.configurations = configurations;
        self.document.active_configuration = active_configuration;
    }

    /// User-authored Rust DSL source buffer when the active document came from `doc.apply_rust_dsl`.
    pub fn authored_rust_source(&self) -> Option<&str> {
        self.document.authored_rust_source.as_deref()
    }

    /// Strict AST ownership map classifying every emitted numeric parameter in `authored_rust_source`.
    pub fn ast_bindings(&self) -> Option<&cadio_design::AstBindingMap> {
        self.document.ast_bindings.as_ref()
    }

    /// Store or clear the user-authored Rust DSL source buffer, AST ownership map, and declared params.
    pub fn set_rust_dsl_state(
        &mut self,
        authored_rust_source: Option<String>,
        ast_bindings: Option<cadio_design::AstBindingMap>,
        declared_params: Vec<cadio_design::DeclaredParam>,
    ) {
        self.document.authored_rust_source = authored_rust_source;
        self.document.ast_bindings = ast_bindings;
        self.document.declared_params = declared_params;
    }

    /// Creation records own their outputs. Only edits in place own their target.
    /// A mirror's target, for example, is the input part.
    fn parameter_owners<'a>(&'a self, record: &'a Record) -> impl Iterator<Item = &'a str> {
        let outputs = record
            .resolved
            .get("created")
            .or_else(|| record.resolved.get("target"));
        // A hand-authored recipe edit can name its target without a resolution.
        let named = record.params["id"]
            .as_str()
            .filter(|_| outputs.is_none() && recipe_edit(record).is_some());
        std::iter::once(record.id.as_str())
            .chain(outputs.into_iter().flatten().map(String::as_str))
            .chain(named)
            .map(|id| self.resolve_feature_alias(id))
    }

    /// Look up the `(record_index, AstOwnership)` for `(feature_id, key)` when AST ownership is active.
    pub fn ast_ownership_for_feature_param(
        &self,
        feature_id: &str,
        key: &str,
    ) -> Option<(usize, &cadio_design::AstOwnership)> {
        let bindings = self.document.ast_bindings.as_ref()?;
        for (record_index, record) in self.program.iter().enumerate().rev() {
            if !self.parameter_owners(record).any(|id| id == feature_id) {
                continue;
            }
            if let Some(ownership) = bindings.get(record_index, key) {
                return Some((record_index, ownership));
            }
        }
        None
    }

    /// Return `(binding_target, expr)` when a feature parameter row (`feature_id`, `key`) is
    /// driven by an active document parameter binding.
    pub fn binding_for_feature_param(&self, feature_id: &str, key: &str) -> Option<(&str, &str)> {
        for record in self.program.iter().rev() {
            if !self.parameter_owners(record).any(|id| id == feature_id) {
                continue;
            }
            let target = if record.command == SET_PARAMS {
                format!("{}.params.{key}", record.id)
            } else {
                format!("{}.{key}", record.id)
            };
            if let Some((target, expr)) = self.document.bindings.get_key_value(&target) {
                return Some((target.as_str(), expr.as_str()));
            }
            // A literal or a machining default replaces an older binding even
            // when both evaluate to the same number.
            if let Some(fields) = recipe_edit(record)
                && recipe_writes(&record.command, fields.as_object()?)
                    .iter()
                    .any(|(field, _)| *field == key)
            {
                return None;
            }
        }
        let direct_feature = format!("{feature_id}.{key}");
        self.document
            .bindings
            .get_key_value(&direct_feature)
            .map(|(target, expr)| (target.as_str(), expr.as_str()))
    }

    fn resolve_binding_record_id(&self, raw_id: &str) -> Option<String> {
        if self.program.iter().any(|record| record.id == raw_id) {
            return Some(raw_id.to_owned());
        }
        self.program
            .iter()
            .find(|record| {
                record
                    .resolved
                    .get("created")
                    .is_some_and(|ids| ids.iter().any(|id| id == raw_id))
            })
            .map(|record| record.id.clone())
    }

    fn build_cadio_document(
        &self,
        parameters: std::collections::BTreeMap<String, String>,
        bindings: std::collections::BTreeMap<String, String>,
        configurations: std::collections::BTreeMap<String, cadio_model::Configuration>,
        active_configuration: Option<String>,
    ) -> cadio_model::Document {
        let mut doc = program::save(self);
        doc.parameters = parameters;
        doc.bindings = bindings;
        doc.configurations = configurations;
        doc.active_configuration = active_configuration;
        doc
    }

    fn apply_document_evaluation(
        &mut self,
        registry: &Registry,
        mut doc: cadio_model::Document,
    ) -> Result<EvaluatedParameters, String> {
        let eval_params = doc.evaluate_parameters().map_err(|err| err.to_string())?;
        let eval_bindings = doc.resolve_bindings().map_err(|err| err.to_string())?;

        if doc.program != self.program {
            if self.try_fast_placement_update(&doc, &eval_params, &eval_bindings, true)?
                || self.try_dirty_body_incremental_rebuild_doc(
                    &doc,
                    &eval_params,
                    &eval_bindings,
                    true,
                    false,
                )?
                || self.try_incremental_document_rebuild(
                    registry,
                    &doc,
                    &eval_params,
                    &eval_bindings,
                )?
            {
                return Ok(EvaluatedParameters {
                    parameters: eval_params,
                    bindings: eval_bindings,
                });
            }
            let started = crate::time::Instant::now();
            let mut replayed =
                program::rebuild(registry, &doc, self).map_err(|err| err.to_string())?;
            replayed.document.parameters = doc.parameters;
            replayed.document.bindings = doc.bindings;
            replayed.document.configurations = doc.configurations;
            replayed.document.active_configuration = doc.active_configuration;
            replayed.document.evaluated_parameters = eval_params.clone();
            replayed.document.evaluated_bindings = eval_bindings.clone();
            self.retain_declared_params_into(&mut replayed);
            replayed.program = doc.program;
            self.replace_with(replayed);
            self.record_full_replay_fallback(started.elapsed().as_secs_f64() * 1000.0);
        } else {
            self.checkpoint();
            self.document.parameters = doc.parameters;
            self.document.bindings = doc.bindings;
            self.document.configurations = doc.configurations;
            self.document.active_configuration = doc.active_configuration;
            self.document.evaluated_parameters = eval_params.clone();
            self.document.evaluated_bindings = eval_bindings.clone();
        }
        Ok(EvaluatedParameters {
            parameters: eval_params,
            bindings: eval_bindings,
        })
    }

    /// Lightweight motion-playback parameter update: attempts the placement-only fast path
    /// without cloning undo checkpoints or serializing the full document. Returns `Ok(true)`
    /// when applied in place, or `Ok(false)` when a full B-Rep rebuild is required.
    pub fn try_set_motion_parameter(&mut self, name: &str, value: f64) -> Result<bool, String> {
        if !value.is_finite() {
            return Err(format!("non-finite motion value for `{name}`"));
        }
        if !cadio_model::is_valid_identifier(name) {
            return Err(format!("invalid parameter identifier `{name}`"));
        }
        if name == "pi" || name == "PI" {
            return Err(format!("cannot shadow built-in constant `{name}`"));
        }
        let mut next_parameters = self.document.parameters.clone();
        next_parameters.insert(name.to_owned(), format!("{value:.4}"));
        // Only clone the program records actually targeted by bindings (e.g. 21 driven mates
        // instead of all 600+ B-Rep construction records in a large assembly).
        let bound_ids: BTreeSet<&str> = self
            .document
            .bindings
            .keys()
            .filter_map(|target| cadio_model::parse_binding_target(target).map(|(id, _)| id))
            .collect();
        let bound_indices: Vec<usize> = self
            .program
            .iter()
            .enumerate()
            .filter_map(|(idx, rec)| bound_ids.contains(rec.id.as_str()).then_some(idx))
            .collect();
        let mut mini_doc = cadio_model::Document::new(
            self.document.id.clone(),
            self.document.name.clone(),
            self.document.units,
        );
        mini_doc.program = bound_indices
            .iter()
            .map(|&idx| self.program[idx].clone())
            .collect();
        mini_doc.parameters = next_parameters;
        mini_doc.bindings = self.document.bindings.clone();
        mini_doc.configurations = self.document.configurations.clone();
        mini_doc.active_configuration = self.document.active_configuration.clone();

        let eval_params = mini_doc
            .evaluate_parameters()
            .map_err(|err| err.to_string())?;
        let eval_bindings = mini_doc.resolve_bindings().map_err(|err| err.to_string())?;

        let mut changed_records: Vec<(usize, cadio_model::Record)> = Vec::new();
        for (&prog_idx, new_rec) in bound_indices.iter().zip(mini_doc.program) {
            if self.program[prog_idx] != new_rec {
                changed_records.push((prog_idx, new_rec));
            }
        }
        if changed_records.is_empty() {
            let changed = self.document.parameters != mini_doc.parameters;
            self.document.parameters = mini_doc.parameters;
            self.document.evaluated_parameters = eval_params;
            self.document.evaluated_bindings = eval_bindings;
            if changed {
                self.mark_motion_edited();
            }
            return Ok(true);
        }
        self.apply_motion_record_updates(
            changed_records,
            mini_doc.parameters,
            mini_doc.bindings,
            mini_doc.configurations,
            mini_doc.active_configuration,
            &eval_params,
            &eval_bindings,
        )
    }

    /// Lightweight motion-playback scalar mate update: solves assembly placements in place
    /// without cloning an undo checkpoint per animation tick.
    pub fn try_set_motion_mate_value(&mut self, id: &str, value: f64) -> Result<bool, String> {
        if !value.is_finite() || id.trim().is_empty() {
            return Err("invalid motion mate value".to_owned());
        }
        if !self.document.mates.iter().any(|m| m.id == id) {
            return Ok(false);
        }
        let mut candidate = self.document.mates.clone();
        cadio_model::mate::apply_mate_value(&mut candidate, id, value)
            .map_err(|err| err.to_string())?;
        let base = self.build_base_placements();
        let active_mates: Vec<cadio_model::mate::AssemblyMate> = candidate
            .iter()
            .filter(|m| base.contains_key(&m.parent.entity) && base.contains_key(&m.child.entity))
            .cloned()
            .collect();
        let solved = self.solve_active_mates_placements(&base, &active_mates)?;
        let dependents = self.dependent_bodies_after_mates(&solved)?;
        for (feat_id, placement) in base {
            self.document
                .base_placements
                .entry(feat_id)
                .or_insert(placement);
        }
        self.document.mates = candidate;
        self.apply_solved_placements(&solved);
        self.document.solved_mates = Some(solved);
        self.install_dependent_bodies(dependents);
        let params = serde_json::json!({ "id": id, "value": value });
        let updated_trailing = self.program.last_mut().is_some_and(|last| {
            let prefix = format!("{}.", last.id);
            if last.command == cadio_model::commands::SET_MATE_VALUE
                && last.params.get("id").and_then(serde_json::Value::as_str) == Some(id)
                && !self
                    .document
                    .bindings
                    .keys()
                    .any(|k| k.starts_with(&prefix))
            {
                last.params = params.clone();
                true
            } else {
                false
            }
        });
        if !updated_trailing {
            self.record(
                cadio_model::commands::SET_MATE_VALUE,
                params,
                &serde_json::json!({ "id": id }),
                Vec::new(),
            );
        }
        self.mark_motion_edited();
        self.pending = None;
        self.invalidate_caches();
        Ok(true)
    }

    /// Fast path for parameter updates that only change mate values or occurrence placements
    /// without mutating any B-Rep geometry, features, or program structure.
    fn try_fast_placement_update(
        &mut self,
        doc: &cadio_model::Document,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
        record_undo: bool,
    ) -> Result<bool, String> {
        if doc.program.len() != self.program.len() {
            return Ok(false);
        }
        let changed_records: Vec<(usize, cadio_model::Record)> = self
            .program
            .iter()
            .zip(doc.program.iter())
            .enumerate()
            .filter(|&(_, (old, new))| old != new)
            .map(|(idx, (_, new))| (idx, new.clone()))
            .collect();
        self.apply_fast_record_updates(
            changed_records,
            doc.parameters.clone(),
            doc.bindings.clone(),
            doc.configurations.clone(),
            doc.active_configuration.clone(),
            eval_params,
            eval_bindings,
            record_undo,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_fast_record_updates(
        &mut self,
        changed_records: Vec<(usize, cadio_model::Record)>,
        parameters: BTreeMap<String, String>,
        bindings: BTreeMap<String, String>,
        configurations: BTreeMap<String, cadio_model::Configuration>,
        active_configuration: Option<String>,
        eval_params: &BTreeMap<String, f64>,
        eval_bindings: &BTreeMap<String, f64>,
        record_undo: bool,
    ) -> Result<bool, String> {
        use cadio_model::commands::{
            MATE, MateParams, OCCURRENCE, OccurrenceParams, PATTERN_CIRCULAR, PATTERN_LINEAR,
            SET_MATE_VALUE, SetMateValueParams,
        };

        if changed_records.is_empty() || self.rollback != self.document.features.len() {
            return Ok(false);
        }

        let mut mate_updates = Vec::new();
        let mut mate_value_updates = Vec::new();
        let mut occurrence_updates = Vec::new();

        for &(idx, ref new) in &changed_records {
            let old = &self.program[idx];
            if old.id != new.id || old.command != new.command || old.resolved != new.resolved {
                return Ok(false);
            }
            match old.command.as_str() {
                MATE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<MateParams>(old.params.clone()),
                        serde_json::from_value::<MateParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    let later = &self.program[idx + 1..];
                    if old_p.id != new_p.id
                        || !self.document.mates.iter().any(|m| m.id == new_p.id)
                        || super::incremental_rebuild::has_later_mate_mutation(later, &new_p.id)
                    {
                        return Ok(false);
                    }
                    let mate = new_p.to_mate();
                    mate.validate().map_err(|err| err.to_string())?;
                    mate_updates.push(mate);
                }
                SET_MATE_VALUE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<SetMateValueParams>(old.params.clone()),
                        serde_json::from_value::<SetMateValueParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    let later = &self.program[idx + 1..];
                    if old_p.id != new_p.id
                        || !self.document.mates.iter().any(|m| m.id == new_p.id)
                        || super::incremental_rebuild::has_later_mate_mutation(later, &new_p.id)
                    {
                        return Ok(false);
                    }
                    mate_value_updates.push((new_p.id, new_p.value));
                }
                OCCURRENCE => {
                    let (Ok(old_p), Ok(new_p)) = (
                        serde_json::from_value::<OccurrenceParams>(old.params.clone()),
                        serde_json::from_value::<OccurrenceParams>(new.params.clone()),
                    ) else {
                        return Ok(false);
                    };
                    if !super::focus_params::occurrence_params_fast_updatable(&old_p, &new_p) {
                        return Ok(false);
                    }
                    let world = new_p.world_placement();
                    if !world.is_finite() {
                        return Ok(false);
                    }
                    let feat_id = match old.resolved.get("created") {
                        Some(created) if created.len() == 1 => created[0].clone(),
                        None if old.at.is_some() => old.id.clone(),
                        _ => return Ok(false),
                    };
                    if !self
                        .document
                        .features
                        .iter()
                        .any(|f| f.id == feat_id && !f.suppressed)
                    {
                        return Ok(false);
                    }
                    let later_touches_occ = self.program[idx + 1..].iter().any(|rec| {
                        rec.resolved
                            .get("beside")
                            .is_some_and(|ids| ids.iter().any(|id| id == &feat_id))
                            || match rec.command.as_str() {
                                "doc.place" | SET_PARAMS | "doc.delete" | "doc.set_suppressed" => {
                                    rec.params.get("id").and_then(serde_json::Value::as_str)
                                        == Some(feat_id.as_str())
                                        || rec
                                            .resolved
                                            .get("target")
                                            .is_some_and(|ids| ids.iter().any(|id| id == &feat_id))
                                }
                                PATTERN_LINEAR | PATTERN_CIRCULAR => {
                                    rec.params
                                        .get("definition")
                                        .and_then(serde_json::Value::as_str)
                                        == Some(feat_id.as_str())
                                }
                                _ => false,
                            }
                    });
                    if later_touches_occ {
                        return Ok(false);
                    }
                    let recipe_params = super::focus_params::occurrence_recipe_params(
                        &new.params,
                        self.resolve_feature_alias(&new_p.definition),
                    );
                    occurrence_updates.push((feat_id, world, recipe_params));
                }
                _ => return Ok(false),
            }
        }

        if mate_updates.is_empty() && mate_value_updates.is_empty() && occurrence_updates.is_empty()
        {
            return Ok(false);
        }

        let mut candidate_mates = self.document.mates.clone();
        for updated in mate_updates {
            if let Some(slot) = candidate_mates.iter_mut().find(|m| m.id == updated.id) {
                *slot = updated;
            }
        }
        for (id, value) in mate_value_updates {
            cadio_model::mate::apply_mate_value(&mut candidate_mates, &id, value)
                .map_err(|err| err.to_string())?;
        }

        let mut base = self.build_base_placements();
        for (feat_id, world, _) in &occurrence_updates {
            base.insert(feat_id.clone(), *world);
        }

        let solved = if !candidate_mates.is_empty() {
            let active_mates: Vec<cadio_model::mate::AssemblyMate> = candidate_mates
                .iter()
                .filter(|m| {
                    base.contains_key(&m.parent.entity) && base.contains_key(&m.child.entity)
                })
                .cloned()
                .collect();
            Some(self.solve_active_mates_placements(&base, &active_mates)?)
        } else {
            None
        };

        let dependents = if let Some(ref solved_tree) = solved {
            self.dependent_bodies_after_mates(solved_tree)?
        } else {
            let occ_tree = cadio_model::mate::SolvedMateTree {
                roots: Vec::new(),
                mates: Vec::new(),
                placements: occurrence_updates
                    .iter()
                    .map(|(id, wp, _)| (id.clone(), *wp))
                    .collect(),
            };
            self.dependent_bodies_after_mates(&occ_tree)?
        };

        if record_undo {
            self.checkpoint();
        }
        for (feat_id, world, params) in occurrence_updates {
            self.document.base_placements.insert(feat_id.clone(), world);
            if let Some(feature) = self.document.features.iter_mut().find(|f| f.id == feat_id) {
                feature.placement = Placement::from_degrees(
                    world.x, world.y, world.z, world.spin, world.tilt, world.roll,
                )
                .normalised();
                feature.recipe = Some(Recipe::new(OCCURRENCE, params));
            }
        }
        if let Some(solved_tree) = solved {
            for (id, placement) in base {
                self.document.base_placements.entry(id).or_insert(placement);
            }
            self.document.mates = candidate_mates;
            self.apply_solved_placements(&solved_tree);
            self.document.solved_mates = Some(solved_tree);
        }
        self.install_dependent_bodies(dependents);
        for (prog_idx, new_rec) in changed_records {
            self.program[prog_idx] = new_rec;
        }
        self.document.parameters = parameters;
        self.document.bindings = bindings;
        self.document.configurations = configurations;
        self.document.active_configuration = active_configuration;
        self.document.evaluated_parameters = eval_params.clone();
        self.document.evaluated_bindings = eval_bindings.clone();
        if !record_undo {
            self.mark_motion_edited();
        }
        self.pending = None;
        self.invalidate_caches();
        Ok(true)
    }

    /// Validate parameters and bindings, resolve binding values into matching `program` records,
    /// and rebuild affected features atomically in one undo step.
    pub fn apply_parameter_changes(
        &mut self,
        registry: &Registry,
        next_parameters: std::collections::BTreeMap<String, String>,
        next_bindings: std::collections::BTreeMap<String, String>,
    ) -> Result<EvaluatedParameters, String> {
        let doc = self.build_cadio_document(
            next_parameters,
            next_bindings,
            self.document.configurations.clone(),
            self.document.active_configuration.clone(),
        );
        self.apply_document_evaluation(registry, doc)
    }

    /// Create or update a named parameter configuration and rebuild active bindings if this
    /// configuration is currently active, in one undo step.
    pub fn set_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
        parameters: std::collections::BTreeMap<String, f64>,
        description: Option<&str>,
    ) -> Result<(), String> {
        let trimmed = name.trim();
        let mut next_configs = self.document.configurations.clone();
        let config = next_configs.entry(trimmed.to_owned()).or_default();
        config.parameters = parameters;
        config
            .validate(trimmed, &self.document.parameters)
            .map_err(|e| e.to_string())?;
        if let Some(text) = description {
            let text = text.trim();
            config.description = (!text.is_empty()).then(|| text.to_owned());
        }

        if self.document.active_configuration.as_deref() == Some(trimmed) {
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                next_configs,
                self.document.active_configuration.clone(),
            );
            self.apply_document_evaluation(registry, doc)?;
        } else {
            self.checkpoint();
            self.document.configurations = next_configs;
        }
        Ok(())
    }

    /// Remove a named configuration in one undo step, clearing `active_configuration` and
    /// rebuilding dependent features when the removed configuration was active.
    pub fn remove_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
    ) -> Result<bool, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("configuration removal names no configuration identity".to_owned());
        }
        if !self.document.configurations.contains_key(trimmed) {
            return Err(format!("no configuration `{trimmed}`"));
        }
        let mut next_configs = self.document.configurations.clone();
        next_configs.remove(trimmed);
        let was_active = self.document.active_configuration.as_deref() == Some(trimmed);
        if was_active {
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                next_configs,
                None,
            );
            self.apply_document_evaluation(registry, doc)?;
        } else {
            self.checkpoint();
            self.document.configurations = next_configs;
        }
        Ok(was_active)
    }

    /// Activate a declared configuration, applying its parameter overrides and rebuilding
    /// dependent features atomically in one undo step.
    pub fn activate_configuration(
        &mut self,
        registry: &Registry,
        name: &str,
    ) -> Result<EvaluatedParameters, String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("configuration activation names no configuration identity".to_owned());
        }
        if !self.document.configurations.contains_key(trimmed) {
            return Err(format!("unknown configuration `{trimmed}`"));
        }
        let mut doc = self.build_cadio_document(
            self.document.parameters.clone(),
            self.document.bindings.clone(),
            self.document.configurations.clone(),
            Some(trimmed.to_owned()),
        );
        if self.document.active_configuration.as_deref() == Some(trimmed) {
            let eval_params = doc.evaluate_parameters().map_err(|err| err.to_string())?;
            let eval_bindings = doc.resolve_bindings().map_err(|err| err.to_string())?;
            if doc.program == self.program
                && eval_params == self.document.evaluated_parameters
                && eval_bindings == self.document.evaluated_bindings
            {
                return Ok(EvaluatedParameters {
                    parameters: eval_params,
                    bindings: eval_bindings,
                });
            }
            let doc = self.build_cadio_document(
                self.document.parameters.clone(),
                self.document.bindings.clone(),
                self.document.configurations.clone(),
                Some(trimmed.to_owned()),
            );
            return self.apply_document_evaluation(registry, doc);
        }
        self.apply_document_evaluation(registry, doc)
    }

    /// Create or update a named parameter expression and rebuild any bound features atomically.
    pub fn set_parameter(
        &mut self,
        registry: &Registry,
        name: &str,
        expr: &str,
    ) -> Result<f64, String> {
        if !cadio_model::is_valid_identifier(name) {
            return Err(format!("invalid parameter identifier `{name}`"));
        }
        if name == "pi" || name == "PI" {
            return Err(format!("cannot shadow built-in constant `{name}`"));
        }
        let expr = expr.trim();
        if expr.is_empty() {
            return Err("parameter expression must not be empty".to_owned());
        }
        let mut next_parameters = self.document.parameters.clone();
        next_parameters.insert(name.to_owned(), expr.to_owned());
        let evaluated = self.apply_parameter_changes(
            registry,
            next_parameters,
            self.document.bindings.clone(),
        )?;
        evaluated
            .parameters
            .get(name)
            .copied()
            .ok_or_else(|| format!("parameter `{name}` failed to evaluate"))
    }

    /// Remove a declared parameter if it is not referenced by any other parameter or binding.
    pub fn remove_parameter(&mut self, name: &str) -> Result<(), String> {
        if !self.document.parameters.contains_key(name) {
            return Err(format!("no parameter `{name}`"));
        }
        for (variant, config) in &self.document.configurations {
            if config.parameters.contains_key(name) {
                return Err(format!(
                    "parameter `{name}` is still overridden by configuration `{variant}`"
                ));
            }
        }
        for (other_name, expr) in &self.document.parameters {
            if other_name == name {
                continue;
            }
            if let Ok(refs) = cadio_model::referenced_identifiers(expr)
                && refs.iter().any(|ident| ident == name)
            {
                return Err(format!(
                    "parameter `{name}` is still referenced by parameter `{other_name}`"
                ));
            }
        }
        for (target, expr) in &self.document.bindings {
            if let Ok(refs) = cadio_model::referenced_identifiers(expr)
                && refs.iter().any(|ident| ident == name)
            {
                return Err(format!(
                    "parameter `{name}` is still referenced by binding `{target}`"
                ));
            }
        }
        self.checkpoint();
        self.document.parameters.remove(name);
        self.document.evaluated_parameters.remove(name);
        self.document.declared_params.retain(|p| p.name != name);
        Ok(())
    }

    /// Bind or unbind `<record_id>.<field_path>` to an expression and rebuild atomically.
    pub fn bind_parameter(
        &mut self,
        registry: &Registry,
        raw_target: &str,
        expr: Option<&str>,
    ) -> Result<(String, Option<f64>), String> {
        let (raw_record, field_path) =
            cadio_model::parse_binding_target(raw_target).ok_or_else(|| {
                format!("binding target `{raw_target}` must be written `<record_id>.<field_path>`")
            })?;
        let mut next_bindings = self.document.bindings.clone();
        match expr {
            Some(expr_src) => {
                let expr_src = expr_src.trim();
                if expr_src.is_empty() {
                    return Err("binding expression must not be empty".to_owned());
                }
                let record_id = self
                    .resolve_binding_record_id(raw_record)
                    .ok_or_else(|| format!("no record with id `{raw_record}`"))?;
                let target = format!("{record_id}.{field_path}");
                next_bindings.insert(target.clone(), expr_src.to_owned());
                let evaluated = self.apply_parameter_changes(
                    registry,
                    self.document.parameters.clone(),
                    next_bindings,
                )?;
                let value = evaluated.bindings.get(&target).copied();
                Ok((target, value))
            }
            None => {
                let exact = raw_target.to_owned();
                let resolved = self
                    .resolve_binding_record_id(raw_record)
                    .map(|record_id| format!("{record_id}.{field_path}"));
                let removed_key = if next_bindings.remove(&exact).is_some() {
                    exact
                } else if let Some(key) = resolved.filter(|k| next_bindings.remove(k).is_some()) {
                    key
                } else {
                    return Err(format!("no binding for `{raw_target}`"));
                };
                self.apply_parameter_changes(
                    registry,
                    self.document.parameters.clone(),
                    next_bindings,
                )?;
                Ok((removed_key, None))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::Arc;

    fn test_registry() -> Registry {
        Registry::new(builtin())
    }

    fn placement_of(session: &Session, id: &str) -> Placement {
        session
            .features()
            .iter()
            .find(|f| f.id == id)
            .expect("feature present")
            .placement
    }

    fn body_ptrs(session: &Session) -> BTreeMap<String, usize> {
        session
            .features()
            .iter()
            .filter_map(|f| {
                f.body
                    .as_ref()
                    .map(|b| (f.id.clone(), Arc::as_ptr(b) as usize))
            })
            .collect()
    }

    fn call_cmd(
        registry: &Registry,
        session: &mut Session,
        id: &str,
        params: serde_json::Value,
    ) -> serde_json::Value {
        let ui = UiSnapshot::default();
        registry
            .call(id, params, session, &ui)
            .expect("command succeeds")
            .result
    }

    #[test]
    fn set_parameter_mate_binding_takes_fast_path_and_matches_full_rebuild() {
        let registry = test_registry();
        let mut session = Session::new();

        let def_a = call_cmd(
            &registry,
            &mut session,
            "doc.create_body",
            json!({ "width": 20.0, "height": 10.0, "above": 10.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let def_b = call_cmd(
            &registry,
            &mut session,
            "doc.create_body",
            json!({ "width": 30.0, "height": 6.0, "above": 6.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_base = call_cmd(
            &registry,
            &mut session,
            cadio_model::commands::OCCURRENCE,
            json!({ "definition": def_a, "x": 0.0, "y": 0.0, "z": 0.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_arm = call_cmd(
            &registry,
            &mut session,
            cadio_model::commands::OCCURRENCE,
            json!({ "definition": def_b, "x": 0.0, "y": 0.0, "z": 0.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();

        call_cmd(
            &registry,
            &mut session,
            cadio_model::commands::MATE,
            json!({
                "id": "crank_rev",
                "parent": { "entity": occ_base, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                "child": { "entity": occ_arm, "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                "kind": { "kind": "revolute", "angle": 0.0 }
            }),
        );

        let mate_record_id = session
            .program()
            .iter()
            .find(|r| r.command == cadio_model::commands::MATE)
            .unwrap()
            .id
            .clone();

        session.set_parameter(&registry, "crank_deg", "0").unwrap();
        session
            .bind_parameter(
                &registry,
                &format!("{mate_record_id}.kind.angle"),
                Some("crank_deg"),
            )
            .unwrap();

        let before_ptrs = body_ptrs(&session);
        let before_placement = placement_of(&session, &occ_arm);

        session.set_parameter(&registry, "crank_deg", "90").unwrap();

        let after_ptrs = body_ptrs(&session);
        assert_eq!(
            before_ptrs, after_ptrs,
            "fast path must reuse existing B-Rep bodies without rebuilding"
        );

        let fast_placement = placement_of(&session, &occ_arm);
        assert!(
            (fast_placement.spin - before_placement.spin).abs() > 1.0,
            "mate-bound parameter update must move child occurrence"
        );

        // Compare against a full program::rebuild of the saved document.
        let saved = program::save(&session);
        let rebuilt = program::rebuild(&registry, &saved, &session).unwrap();
        let rebuilt_placement = placement_of(&rebuilt, &occ_arm);
        assert!((fast_placement.x - rebuilt_placement.x).abs() < 1e-9);
        assert!((fast_placement.y - rebuilt_placement.y).abs() < 1e-9);
        assert!((fast_placement.z - rebuilt_placement.z).abs() < 1e-9);
        assert!((fast_placement.spin - rebuilt_placement.spin).abs() < 1e-9);
        assert!((fast_placement.tilt - rebuilt_placement.tilt).abs() < 1e-9);
        assert!((fast_placement.roll - rebuilt_placement.roll).abs() < 1e-9);

        // Undo and redo must stay intact and accurate.
        assert!(session.undo());
        assert_eq!(session.evaluated_parameters().get("crank_deg"), Some(&0.0));
        assert!((placement_of(&session, &occ_arm).spin - before_placement.spin).abs() < 1e-9);
        assert!(session.redo());
        assert_eq!(session.evaluated_parameters().get("crank_deg"), Some(&90.0));
        assert!((placement_of(&session, &occ_arm).spin - fast_placement.spin).abs() < 1e-9);
    }

    #[test]
    fn set_parameter_occurrence_placement_takes_fast_path_and_matches_full_rebuild() {
        let registry = test_registry();
        let mut session = Session::new();

        let def_a = call_cmd(
            &registry,
            &mut session,
            "doc.create_body",
            json!({ "width": 10.0, "height": 10.0, "above": 10.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_id = call_cmd(
            &registry,
            &mut session,
            cadio_model::commands::OCCURRENCE,
            json!({ "definition": def_a, "x": 5.0, "y": 0.0, "z": 0.0 }),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let occ_record_id = session
            .program()
            .iter()
            .find(|r| r.command == cadio_model::commands::OCCURRENCE)
            .unwrap()
            .id
            .clone();

        session.set_parameter(&registry, "offset_x", "5").unwrap();
        session
            .bind_parameter(&registry, &format!("{occ_record_id}.x"), Some("offset_x"))
            .unwrap();

        let before_ptrs = body_ptrs(&session);
        session.set_parameter(&registry, "offset_x", "42").unwrap();
        assert_eq!(
            before_ptrs,
            body_ptrs(&session),
            "occurrence placement fast path must reuse existing B-Rep bodies"
        );
        assert!((placement_of(&session, &occ_id).x - 42.0).abs() < 1e-9);

        let saved = program::save(&session);
        let rebuilt = program::rebuild(&registry, &saved, &session).unwrap();
        assert!((placement_of(&rebuilt, &occ_id).x - 42.0).abs() < 1e-9);

        assert!(session.undo());
        assert!((placement_of(&session, &occ_id).x - 5.0).abs() < 1e-9);
    }
}

use super::*;

impl EvalCtx<'_> {
    pub(super) fn formula_or_loop(&self, expr: String, line: usize) -> ScalarOrigin {
        match self.active_loop() {
            Some(loop_line) => ScalarOrigin::Loop { loop_line, expr },
            None => ScalarOrigin::Formula { expr, line },
        }
    }

    pub(super) fn scale_scalar(&self, s: TrackedScalar, factor: f64, span: Span) -> TrackedScalar {
        let line = self.source.line_col(span).0;
        let expr_text = self.source.slice(span).trim().to_owned();
        let model_expr = s
            .model_expr
            .as_deref()
            .map(|m| format!("({m}) * {}", fmt_rust_float(factor)));
        TrackedScalar {
            value: clean_zero(s.value * factor),
            origin: self.formula_or_loop(expr_text, line),
            model_expr,
            refs_param: s.refs_param,
        }
    }

    pub(super) fn scalar_fields(
        &self,
        items: &[(&str, TrackedScalar)],
        active_loop: Option<usize>,
    ) -> Vec<FieldRecordEntry> {
        items
            .iter()
            .map(|(k, s)| FieldRecordEntry {
                json_key: (*k).to_owned(),
                ownership: s.to_ownership(active_loop, k),
                binding_expr: s.as_binding_expr(),
            })
            .collect()
    }

    pub(super) fn ensure_feature_id_free(
        &self,
        part: &Part,
        id: &str,
        span: Span,
    ) -> Result<(), DslEvalError> {
        let identity = FeatureId::new(part.name(), id).map_err(|err| self.source.err(span, err))?;
        let qualified = identity.qualified();
        if let Some(existing) = part.feature_claiming_id(&qualified) {
            return Err(self.source.err(
                span,
                format!(
                    "duplicate feature id `{qualified}` (first declared at {})",
                    existing.at
                ),
            ));
        }
        Ok(())
    }

    pub(super) fn validate_cmd(
        &self,
        part: &Part,
        id: &str,
        cmd: &Command,
        span: Span,
    ) -> Result<(), DslEvalError> {
        self.ensure_feature_id_free(part, id, span)?;
        cadio_model::commands::validate(cmd).map_err(|err| self.source.err(span, err))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn validate_box(
        &self,
        part: &Part,
        id: &str,
        plane: Option<&str>,
        width: f64,
        height: f64,
        below: f64,
        above: f64,
        span: Span,
    ) -> Result<(), DslEvalError> {
        let effective_plane = plane
            .filter(|p| !part.has_datum_plane(p))
            .map(ToOwned::to_owned);
        let cmd = Command::CreateBody(CreateBodyParams {
            width,
            height,
            below,
            above,
            name: None,
            plane: effective_plane,
        });
        self.validate_cmd(part, id, &cmd, span)
    }
}

// --- Final Document & AstBindingMap Assembly ---

pub(super) fn build_evaluated_design(
    ctx: EvalCtx<'_>,
    project: Option<Document>,
) -> Result<EvaluatedDesign, DslEvalError> {
    let mut document = project.unwrap_or_else(|| {
        let doc_name = ctx
            .parts
            .first()
            .map(|p| p.part.name().to_owned())
            .or_else(|| ctx.weldments.first().map(|w| w.weldment.name().to_owned()))
            .or_else(|| ctx.assemblies.first().map(|a| a.assembly.name().to_owned()))
            .unwrap_or_else(|| "design".to_owned());
        let doc_id = DocumentId::new(&doc_name)
            .or_else(|_| DocumentId::new("design"))
            .unwrap_or_else(|e| panic!("fallback document id invalid: {e}"));

        Document::new(doc_id, doc_name, Unit::Millimetre)
    });
    document.parameters = ctx.parameters;

    let mut binding_map = AstBindingMap::default();
    let mut explicit_binds: Vec<ExplicitBind> = Vec::new();

    for tp in &ctx.parts {
        for (name, expr) in tp.part.parameters() {
            document.parameters.insert(name.clone(), expr.clone());
        }
        for (target, expr) in tp.part.bindings() {
            document.bindings.insert(target.clone(), expr.clone());
        }
        for (entity, material) in tp.part.entity_materials() {
            document
                .entity_materials
                .insert(entity.clone(), material.clone());
        }
        explicit_binds.extend(tp.explicit_binds.iter().cloned());

        let records = tp.part.lower();
        for (mut record, meta) in records.into_iter().zip(tp.feature_metas.iter()) {
            record.at = Some(SourceLocation::new("src/lib.rs", meta.line as u32));
            let record_index = document.program.len();
            let record_id = record.id.clone();
            document.push(record);
            for entry in &meta.fields {
                binding_map.entries.insert(
                    (record_index, entry.json_key.clone()),
                    entry.ownership.clone(),
                );
                if let Some(expr) = &entry.binding_expr {
                    let target = format!("{record_id}.{}", entry.json_key);
                    document
                        .bindings
                        .entry(target)
                        .or_insert_with(|| expr.clone());
                }
            }
        }
    }

    for tw in &ctx.weldments {
        for (entity, material) in tw.weldment.entity_materials() {
            document
                .entity_materials
                .insert(entity.clone(), material.clone());
        }
        for record in tw.weldment.lower() {
            let record_index = document.program.len();
            let record_id = record.id.clone();
            document.push(record);
            if let Some(meta) = tw.member_metas.get(&record_id) {
                for entry in &meta.fields {
                    binding_map.entries.insert(
                        (record_index, entry.json_key.clone()),
                        entry.ownership.clone(),
                    );
                    if let Some(expr) = &entry.binding_expr {
                        let target = format!("{record_id}.{}", entry.json_key);
                        document
                            .bindings
                            .entry(target)
                            .or_insert_with(|| expr.clone());
                    }
                }
            }
        }
    }

    let raw_parts = inputs::resolve(
        ctx.parts,
        ctx.overrides,
        ctx.matched_overrides,
        &mut document,
    )?;
    let raw_assemblies: Vec<Assembly> = ctx
        .assemblies
        .iter()
        .map(|ta| ta.assembly.clone())
        .collect();

    let part_placements = crate::part_placements(&raw_parts);
    let solved = Assembly::try_solve_leaves_with_part_placements(&raw_assemblies, &part_placements)
        .map_err(|err| DslEvalError::new(1, 1, err))?;
    for leaf in solved.leaves {
        let Some(&(assembly, index)) = leaf.path.last() else {
            continue;
        };
        let source = ctx.assemblies[assembly].occurrence_metas.get(index);
        let at_line = source.map_or(1, |m| m.line);
        let part_local = part_placements.get(&leaf.definition);
        let meta_opt = placement::mount_fields(
            &ctx.assemblies,
            &leaf,
            solved.driven_by.get(&leaf.id),
            at_line,
            part_local,
        );
        let resolved_def = crate::definition_of(&raw_parts, &leaf.definition);
        let record = leaf
            .record(&raw_assemblies, resolved_def.clone())
            .map_err(|err| DslEvalError::new(at_line, 1, err))?;
        let record_index = document.program.len();
        let record_id = leaf.id;
        if !document.entity_materials.contains_key(&record_id) {
            let inherited = resolved_def
                .as_deref()
                .and_then(|def| document.entity_materials.get(def))
                .or_else(|| document.entity_materials.get(&leaf.definition))
                .or_else(|| {
                    raw_parts
                        .iter()
                        .find(|p| p.name() == leaf.definition)
                        .and_then(|part| {
                            part.features()
                                .iter()
                                .rev()
                                .find_map(|f| document.entity_materials.get(&f.id.qualified()))
                        })
                })
                .cloned();
            if let Some(material) = inherited {
                document
                    .entity_materials
                    .insert(record_id.clone(), material);
            }
        }
        document.push(record.at(SourceLocation::new("src/lib.rs", at_line as u32)));
        if let Some(meta) = meta_opt {
            for entry in &meta.fields {
                binding_map.entries.insert(
                    (record_index, entry.json_key.clone()),
                    entry.ownership.clone(),
                );
                if let Some(expr) = &entry.binding_expr {
                    let target = format!("{record_id}.{}", entry.json_key);
                    document
                        .bindings
                        .entry(target)
                        .or_insert_with(|| expr.clone());
                }
            }
        }
    }

    for (ta, rules) in ctx.assemblies.iter().zip(&solved.rules) {
        for (index, ((owner, source), fit)) in rules.fits.iter().enumerate() {
            let params = fit.params(&|name| crate::definition_of(&raw_parts, name));
            let meta = ctx.assemblies[*owner].fit_metas.get(*source);
            let at_line = meta.map(|m| m.line).unwrap_or(1);
            let record_index = document.program.len();
            let record_id = format!("{}/fit#{index}", ta.assembly.name());
            document.push(
                Record::new(
                    record_id.clone(),
                    cadio_model::commands::FIT,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(SourceLocation::new("src/lib.rs", at_line as u32)),
            );
            if let Some(meta) = meta {
                for entry in &meta.fields {
                    binding_map.entries.insert(
                        (record_index, entry.json_key.clone()),
                        entry.ownership.clone(),
                    );
                    if let Some(expr) = &entry.binding_expr {
                        let target = format!("{record_id}.{}", entry.json_key);
                        document
                            .bindings
                            .entry(target)
                            .or_insert_with(|| expr.clone());
                    }
                }
            }
        }
    }

    for (ta, rules) in ctx.assemblies.iter().zip(&solved.rules) {
        for (index, ((owner, source), mate)) in rules.mates.iter().enumerate() {
            let params = MateParams {
                id: mate.id.clone(),
                parent: mate.parent.clone(),
                child: mate.child.clone(),
                kind: mate.kind.clone(),
            };
            let meta = ctx.assemblies[*owner].mate_metas.get(*source);
            let at_line = meta.map(|m| m.line).unwrap_or(1);
            let record_index = document.program.len();
            let record_id = format!("{}/mate#{index}", ta.assembly.name());
            document.push(
                Record::new(
                    record_id.clone(),
                    MATE,
                    serde_json::to_value(params).unwrap_or(serde_json::Value::Null),
                )
                .at(SourceLocation::new("src/lib.rs", at_line as u32)),
            );
            if let Some(meta) = meta {
                for entry in &meta.fields {
                    binding_map.entries.insert(
                        (record_index, entry.json_key.clone()),
                        entry.ownership.clone(),
                    );
                    if let Some(expr) = &entry.binding_expr {
                        let target = format!("{record_id}.{}", entry.json_key);
                        document
                            .bindings
                            .entry(target)
                            .or_insert_with(|| expr.clone());
                    }
                }
            }
        }
    }

    document
        .resolve_bindings()
        .map_err(|err| DslEvalError::new(1, 1, err.to_string()))?;

    // Explicit `.bind(target, expr)` overrides any literal classification on that target with
    // `FormulaLocked` carrying the resolved scalar value.
    for bind in explicit_binds {
        if let Some((record_id, field_path)) = cadio_model::parse_binding_target(&bind.target)
            && let Some((record_index, record)) = document
                .program
                .iter()
                .enumerate()
                .find(|(_, r)| r.id == record_id)
            && let Some(resolved_val) = read_json_f64(&record.params, field_path)
        {
            let key = (record_index, field_path.to_owned());
            if !matches!(
                binding_map.entries.get(&key),
                Some(AstOwnership::LoopLocked { .. })
            ) {
                binding_map.entries.insert(
                    key,
                    AstOwnership::FormulaLocked {
                        expr: bind.expr,
                        line: bind.line,
                        value: resolved_val,
                    },
                );
            }
        }
    }

    let declared_params = ctx.declared_params;
    Ok(EvaluatedDesign {
        document,
        parts: raw_parts,
        assemblies: raw_assemblies,
        bindings: binding_map,
        declared_params,
    })
}

pub(super) fn locked_placement_meta(placed: Placement, line: usize, reason: &str) -> FeatureMeta {
    let offset = placed.offset();
    let fields = [
        ("x", offset[0]),
        ("y", offset[1]),
        ("z", offset[2]),
        ("spin", placed.turn()),
        ("tilt", placed.tilt()),
        ("roll", placed.roll()),
    ]
    .into_iter()
    .map(|(k, v)| FieldRecordEntry {
        json_key: k.to_owned(),
        ownership: AstOwnership::FormulaLocked {
            expr: format!("{reason} ({k})"),
            line,
            value: v,
        },
        binding_expr: None,
    })
    .collect();
    FeatureMeta { line, fields }
}

fn read_json_f64(value: &serde_json::Value, path: &str) -> Option<f64> {
    let mut cursor = value;
    for part in path.split('.') {
        if let Some((field, rest)) = part.split_once('[') {
            if !field.is_empty() {
                cursor = cursor.get(field)?;
            }
            let mut rem = rest;
            loop {
                let (idx_str, after) = rem.split_once(']')?;
                let idx: usize = idx_str.parse().ok()?;
                cursor = cursor.get(idx)?;
                if after.is_empty() {
                    break;
                }
                rem = after.strip_prefix('[')?;
            }
        } else {
            cursor = cursor.get(part)?;
        }
    }
    cursor.as_f64()
}

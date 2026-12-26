//! Reconstruct local assembly definitions from evaluated parent frames.
use super::*;
use cadio_model::OccurrencePlacement as At;

pub(super) fn emit<'a>(
    body: &mut SourceWriter,
    imports: &mut UsedImports,
    bindings: &mut LiftContext<'a>,
    assembly_records: &[(usize, &'a Record)],
    document: &Document,
    assembly_params: &[&str],
    used_fn_names: &mut BTreeSet<String>,
) -> (Vec<String>, Vec<String>) {
    let mut assembly_fn_names = Vec::new();
    let mut assembly_entries = Vec::new();
    if !assembly_records.is_empty() {
        let groups = match collect(assembly_records, bindings) {
            Ok(groups) => groups,
            Err(reason) => {
                for &(index, record) in assembly_records {
                    emit_unlifted_comment(
                        body,
                        "",
                        index,
                        record,
                        reason.clone(),
                        &collect_entity_ids(record),
                    );
                }
                Vec::new()
            }
        };
        for (name, steps) in groups {
            let asm_fn = unique_ident(&sanitize_ident(&name, "assembly"), used_fn_names);
            assembly_fn_names.push(asm_fn.clone());
            assembly_entries.push(name.clone());
            body.push_line("");
            body.push_line(&format!("pub fn {asm_fn}() -> Result<Assembly, String> {{"));
            let used = needed_parameters(
                document,
                steps.iter().flat_map(|step| {
                    let (fields, seed) = match step {
                        Step::Place { fields, .. } => (Some(fields), None),
                        Step::Original(i, record) => (
                            bindings.bindings_by_record.get(record.id.as_str()),
                            bindings
                                .pattern_seeds
                                .get(i)
                                .and_then(|(_, r)| bindings.bindings_by_record.get(r.id.as_str())),
                        ),
                    };
                    fields
                        .into_iter()
                        .chain(seed)
                        .flat_map(|f| f.values().copied())
                }),
            );
            let names: Vec<_> = assembly_params
                .iter()
                .copied()
                .filter(|name| used.contains(name))
                .collect();
            emit_param_decls(body, &document.parameters, &names);
            body.push_line(&format!(
                "    let mut assembly = Assembly::new({});",
                rust_str(&name)
            ));
            for step in steps {
                step.emit(body, imports, bindings);
            }
            body.push_line("    Ok(assembly)");
            body.push_line("}");
        }
    }

    (assembly_fn_names, assembly_entries)
}

enum Step<'a> {
    Original(usize, &'a Record),
    Place {
        definition: String,
        at: At,
        fields: BTreeMap<&'a str, &'a str>,
        quantity: i64,
        flexible: bool,
        sources: Vec<(usize, &'a Record)>,
    },
}

impl Step<'_> {
    fn emit(self, w: &mut SourceWriter, imports: &mut UsedImports, bindings: &LiftContext<'_>) {
        match self {
            Self::Original(index, record) => {
                let ids = collect_entity_ids(record);
                if let Err(reason) = emit_assembly_step(w, imports, bindings, index, record, &ids) {
                    emit_unlifted_comment(w, "    ", index, record, reason, &ids);
                }
            }
            Self::Place {
                definition,
                at,
                fields,
                quantity,
                flexible,
                sources,
            } => {
                let value = |key: &str, n| {
                    fields
                        .get(key)
                        .map_or_else(|| fmt_f64(n), |expr| format_rust_expr(expr))
                };
                let line = w.current_line();
                let place_method = if flexible { "place_flexible" } else { "place" };
                w.push_str(&format!(
                    "    assembly = assembly.{place_method}({}, Placement::at(mm({}), mm({}), mm({}))",
                    rust_str(&definition),
                    value("x", at.x),
                    value("y", at.y),
                    value("z", at.z)
                ));
                for (method, key, degrees) in [
                    ("turned", "spin", at.spin),
                    ("tilted", "tilt", at.tilt),
                    ("rolled", "roll", at.roll),
                ] {
                    if degrees != 0. || fields.contains_key(key) {
                        w.push_str(&format!(".{method}({})", value(key, degrees)));
                    }
                }
                w.push_line(&format!(", {quantity})?;"));
                for (i, r) in sources {
                    w.record_line_range(line, line, i, &r.id, &collect_entity_ids(r));
                }
            }
        }
    }

    fn equivalent(&self, other: &Self) -> bool {
        let (
            Self::Place {
                definition: a,
                at: p,
                fields: left,
                quantity: n,
                flexible: fa,
                ..
            },
            Self::Place {
                definition: b,
                at: q,
                fields: right,
                quantity: m,
                flexible: fb,
                ..
            },
        ) = (self, other)
        else {
            return false;
        };
        let d = p.relative_to(*q);
        a == b
            && left == right
            && n == m
            && fa == fb
            && [d.x, d.y, d.z, d.spin, d.tilt, d.roll]
                .iter()
                .all(|v| v.abs() < 1e-9)
    }
}

type Group<'a> = (String, Vec<Step<'a>>);

fn collect<'a>(
    records: &[(usize, &'a Record)],
    bindings: &mut LiftContext<'a>,
) -> Result<Vec<Group<'a>>, String> {
    if !records
        .iter()
        .any(|(_, r)| r.params.get("assembly_path").is_some())
    {
        let name = "assembly";
        if let Some(res) = bindings.flat_assembly_bind.take() {
            res?;
        } else {
            bindings.bind_placements(name, records)?;
        }
        return Ok(vec![(
            name.into(),
            records.iter().map(|&(i, r)| Step::Original(i, r)).collect(),
        )]);
    }
    let mut mounts = BTreeMap::new();
    let mut groups: Vec<Group<'a>> = Vec::new();
    for &(index, r) in records {
        if r.command != OCCURRENCE {
            continue;
        }
        let p: OccurrenceParams =
            serde_json::from_value(r.params.clone()).map_err(|e| e.to_string())?;
        p.validate_path()?;
        let Some(root) = p.assembly_path.first() else {
            return Err("mixed local and mounted placements need an explicit assembly".into());
        };
        if root.placement != At::at_origin() || root.quantity != 1 {
            return Err(format!("cannot recover the local placement of `{}`", r.id));
        }
        let mut path = Vec::new();
        let mut parent: Option<usize> = None;
        let mut fields = bindings
            .bindings_by_record
            .get(r.id.as_str())
            .cloned()
            .unwrap_or_default();
        let mut take_fields = |prefix: &str| {
            let mut selected = BTreeMap::new();
            for key in ["x", "y", "z", "spin", "tilt", "roll"] {
                if let Some(expr) = fields.remove(format!("{prefix}{key}").as_str()) {
                    selected.insert(key, expr);
                }
            }
            selected
        };
        let mut quantity = p.quantity;
        for (depth, frame) in p.assembly_path.iter().enumerate() {
            path.push(frame.usage.clone());
            if quantity % frame.quantity != 0 {
                return Err(format!(
                    "unequal quantities across mounts of `{}`",
                    frame.name
                ));
            }
            quantity /= frame.quantity;
            let mount_fields = take_fields(&format!("assembly_path[{depth}].placement."));
            if depth == 0 && !mount_fields.is_empty() {
                return Err(format!("root of `{}` has placement bindings", r.id));
            }
            let (slot, first, first_fields) = mounts.entry(path.clone()).or_insert_with(|| {
                if let Some(i) = parent {
                    groups[i].1.push(Step::Place {
                        definition: frame.product.clone(),
                        at: frame.placement,
                        fields: mount_fields.clone(),
                        quantity: frame.quantity,
                        flexible: false,
                        sources: Vec::new(),
                    });
                }
                groups.push((frame.product.clone(), Vec::new()));
                (groups.len() - 1, frame.clone(), mount_fields.clone())
            });
            if *first != *frame || mount_fields != *first_fields {
                return Err(format!(
                    "conflicting placements for mount `{}`",
                    frame.usage
                ));
            }
            parent = Some(*slot);
        }
        let target = bindings.definition(&p.definition)?;
        let definition = bindings
            .final_parts
            .get(target)
            .cloned()
            .unwrap_or_else(|| target.to_owned());
        let at = At {
            x: p.x,
            y: p.y,
            z: p.z,
            spin: p.spin,
            tilt: p.tilt,
            roll: p.roll,
        };
        let local = take_fields("");
        if let Some(key) = fields.keys().next() {
            return Err(format!("cannot lift placement binding `{}.{key}`", r.id));
        }
        let Some(parent_idx) = parent else {
            return Err(format!("empty mount path for `{}`", r.id));
        };
        groups[parent_idx].1.push(Step::Place {
            definition,
            at,
            quantity,
            flexible: p.flexible,
            fields: local,
            sources: vec![(index, r)],
        });
    }
    let mut products: Vec<Group<'a>> = Vec::new();
    for (name, steps) in groups {
        if let Some((_, existing)) = products.iter_mut().find(|(product, _)| product == &name) {
            if existing.len() != steps.len()
                || !existing.iter().zip(&steps).all(|(a, b)| a.equivalent(b))
            {
                return Err(format!("mounts of `{name}` have distinct contents"));
            }
            // Emit one definition, but link each local placement to every
            // occurrence contributed by that same step across mounts.
            for (step, copy) in existing.iter_mut().zip(steps) {
                if let (Step::Place { sources, .. }, Step::Place { sources: more, .. }) =
                    (step, copy)
                {
                    sources.extend(more);
                }
            }
        } else {
            products.push((name, steps));
        }
    }
    for &(index, r) in records {
        if r.command == OCCURRENCE {
            continue;
        }
        let owner = r.id.rsplit_once('/').map(|(owner, _)| owner);
        let (_, steps) = products
            .iter_mut()
            .find(|(name, _)| Some(name.as_str()) == owner)
            .ok_or_else(|| format!("no parent assembly for `{}`", r.id))?;
        steps.push(Step::Original(index, r));
    }
    Ok(products)
}

pub(super) fn emit_entity_materials(
    body: &mut SourceWriter,
    document: &Document,
    bindings: &LiftContext<'_>,
    part_name: &str,
    part_index: usize,
    part_order: &[String],
) {
    let prefix = format!("{part_name}/");
    for (entity_id, material) in &document.entity_materials {
        let resolved = bindings.definition(entity_id).unwrap_or(entity_id.as_str());
        let local = if let Some(stripped) = resolved
            .strip_prefix(&prefix)
            .filter(|rest| !rest.contains('/'))
        {
            Some(stripped)
        } else if part_index == 0
            && !part_order.iter().any(|other| {
                resolved
                    .strip_prefix(&format!("{other}/"))
                    .is_some_and(|rest| !rest.contains('/'))
            })
        {
            Some(resolved)
        } else {
            None
        };
        if let Some(target) = local {
            body.push_line(&format!(
                "        .material({}, {})",
                rust_str(target),
                rust_str(material)
            ));
        }
    }
}

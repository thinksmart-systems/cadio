//! Three-way merge of authored engineering values. The caller must replay the
//! candidate against the actual kernel and linked files before writing it.
use crate::{Document, Record, commands};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Conflict {
    pub target: String,
    pub reason: String,
}

fn conflict(target: &str, reason: &str) -> Conflict {
    Conflict {
        target: target.into(),
        reason: reason.into(),
    }
}

fn choose<T: PartialEq>(target: &str, base: T, ours: T, theirs: T) -> Result<T, Conflict> {
    if ours == theirs || theirs == base {
        Ok(ours)
    } else if ours == base {
        Ok(theirs)
    } else {
        Err(conflict(target, "both sides changed this value"))
    }
}

fn entries<T: Clone + PartialEq>(
    path: &str,
    [base, ours, theirs]: [&BTreeMap<String, T>; 3],
) -> Result<BTreeMap<String, T>, Conflict> {
    let mut result = BTreeMap::new();
    for key in ours.keys().chain(theirs.keys()).collect::<BTreeSet<_>>() {
        let field = format!("{path}.{key}");
        if let Some(value) = choose(&field, base.get(key), ours.get(key), theirs.get(key))? {
            result.insert(key.clone(), value.clone());
        }
    }
    Ok(result)
}

type Sides<'a, T> = [Option<&'a T>; 3];

// Arrays are a single engineering value. Never splice vertices or selectors by index.
fn fields(path: &str, [base, ours, theirs]: Sides<'_, Value>) -> Result<Option<Value>, Conflict> {
    if let Ok(value) = choose(path, base, ours, theirs) {
        return Ok(value.cloned());
    }
    let (Some(Value::Object(a)), Some(Value::Object(b))) = (ours, theirs) else {
        return Err(conflict(path, "competing values or deletion"));
    };
    if base.is_some_and(|v| !v.is_object()) {
        return Err(conflict(path, "the type of this value changed"));
    }
    let mut result = serde_json::Map::new();
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        let before = base.and_then(|v| v.get(key));
        if let Some(v) = fields(&format!("{path}.{key}"), [before, a.get(key), b.get(key)])? {
            result.insert(key.clone(), v);
        }
    }
    Ok(Some(Value::Object(result)))
}

fn statement(id: &str, [base, a, b]: Sides<'_, Record>) -> Result<Option<Record>, Conflict> {
    if let Ok(value) = choose(id, base, a, b) {
        return Ok(value.cloned());
    }
    let (Some(a), Some(b)) = (a, b) else {
        return Err(conflict(id, "deleted statement was edited"));
    };
    let target = a.params.get("id");
    // Only assignments to an existing feature may share a new history id.
    if base.is_none() && (a.command != "doc.set_params" || target.is_none()) {
        return Err(conflict(id, "different new statements share an id"));
    }
    let same_target = |r: &Record| {
        r.command == a.command && r.resolved == a.resolved && r.params.get("id") == target
    };
    if !same_target(b) || base.is_some_and(|r| !same_target(r)) {
        return Err(conflict(id, "operation or target changed"));
    }
    let mut result = a.clone();
    let source = base.and_then(|r| r.at.as_ref());
    let path = format!("{id}.source");
    result.at = choose(&path, source, a.at.as_ref(), b.at.as_ref())?.cloned();
    let before = base.map(|r| &r.params);
    result.params = fields(id, [before, Some(&a.params), Some(&b.params)])?
        .ok_or_else(|| conflict(id, "missing statement parameters"))?;
    Ok(Some(result))
}

// A saved record carries the last evaluated numbers. Compare the expressions
// that own those fields instead, including bound coordinates inside arrays.
fn authored_records(doc: &Document) -> Result<BTreeMap<&str, Record>, Conflict> {
    let records = doc.program.iter().map(|r| (r.id.as_str(), r.clone()));
    let mut records = BTreeMap::from_iter(records);
    for (target, expr) in &doc.bindings {
        let (id, path) = crate::parse_binding_target(target)
            .ok_or_else(|| conflict(target, "invalid binding target"))?;
        let record = records
            .get_mut(id)
            .ok_or_else(|| conflict(target, "missing bound statement"))?;
        let slot = crate::expression::binding_slot(record, path)
            .map_err(|e| conflict(target, &e.to_string()))?;
        *slot = Value::String(expr.clone());
    }
    Ok(records)
}

// A source edit and an appended inspector edit can write the same dimension
// under different record IDs. Compare the final assignment in each branch.
#[derive(Clone, PartialEq)]
struct Assignment<'a> {
    value: &'a Value,
    expressions: Vec<&'a str>,
}

fn ids(value: &Value) -> impl Iterator<Item = &str> {
    let list = value.as_array().into_iter().flatten();
    std::iter::once(value).chain(list).filter_map(Value::as_str)
}

fn assignments<'a>(
    doc: &'a Document,
    records: impl Iterator<Item = &'a Record>,
) -> Result<BTreeMap<String, Assignment<'a>>, Conflict> {
    let mut features = Vec::new();
    let mut values = BTreeMap::<String, Assignment>::new();
    let mut joints = BTreeMap::new();
    let mut instances = BTreeMap::new();
    let mut aliases = BTreeMap::new();
    let enabled = Assignment {
        value: &Value::Bool(true),
        expressions: Vec::new(),
    };
    for r in records {
        let cmd = r.command.as_str();
        let resolved = |role| r.resolved.get(role)?.first().map(String::as_str);
        // Source edits name the result of the edit, as in program replay.
        if let (Some(_), Some(id)) = (&r.at, resolved("target")) {
            let source = aliases.get(id).copied().unwrap_or(id);
            aliases.insert(r.id.as_str(), resolved("created").unwrap_or(source));
        }
        let canonical = |id| aliases.get(id).copied().unwrap_or(id);
        let param = |key: &str| r.params[key].as_str();
        let literal = param("id").or_else(|| param("target"));
        let recipe_target = r
            .recipe_target(features.last().copied(), canonical)
            .map_err(|why| conflict(&r.id, &why))?;
        let target =
            recipe_target.or_else(|| literal.or_else(|| resolved("target")).map(canonical));
        let may_create = r.may_create_feature();
        let created = resolved("created").or_else(|| {
            (may_create && r.at.is_some() && target.is_none()).then_some(r.id.as_str())
        });
        if let Some(ids) = r.resolved.get("created") {
            features.extend(ids.iter().map(String::as_str));
        } else if let Some(id) = created {
            features.push(id);
        } else if may_create && target.is_none() {
            // An unreported creation makes the next implicit target unknown.
            features.clear();
        }
        // Placing a definition hides it once. Later instances respect an explicit Show.
        let params = r.params.get("params").unwrap_or(&r.params);
        if let Some(def) = params["definition"].as_str().map(canonical)
            && !matches!(cmd, commands::LINK_COMPONENT | commands::RELOAD_LINKS)
        {
            if !instances.values().any(|&prior| prior == def) {
                values.insert(format!("feature.{def}.hidden"), enabled.clone());
            }
            let placed = r.resolved.get("created").into_iter().flatten();
            for instance in placed.map(String::as_str).chain(created.or(target)) {
                instances.insert(instance, def);
            }
        }
        let sources: &[&str] = match cmd {
            commands::BOOLEAN => &["a", "b", "tools"],
            commands::CUT => &["target", "tool"],
            commands::SHELL => &["id"],
            commands::PARTITION => &["bodies"],
            commands::SWEEP if params["source"].is_null() => &["profile", "on"],
            _ => &[],
        };
        for id in sources.iter().flat_map(|k| ids(&params[*k])).map(canonical) {
            values.insert(format!("feature.{id}.suppressed"), enabled.clone());
        }
        let retire =
            |map: &mut BTreeMap<String, _>, key: String| map.retain(|k, _| !k.starts_with(&key));
        if r.deletes_features() {
            let deleted = ids(&r.params["id"]).chain(ids(&r.params["ids"])).chain(
                r.resolved
                    .get("deleted")
                    .into_iter()
                    .flatten()
                    .map(String::as_str),
            );
            for id in deleted.map(canonical) {
                features.retain(|&live| live != id);
                instances.remove(id);
                retire(&mut values, format!("feature.{id}."));
                retire(&mut values, format!("motion.{id}."));
            }
            continue;
        }
        // In-place geometry and placement edits re-solve the assembly from base poses.
        let metadata = ["doc.set_hidden", "doc.rename_feature", "doc.set_feature"].contains(&cmd);
        let rebuild = match cmd {
            commands::MATE | commands::PARTITION => true,
            commands::DRAG_DOF => false,
            "doc.set_suppressed" => {
                let Some(id) = target else { continue };
                let prior = values.get(&format!("feature.{id}.suppressed")) == Some(&enabled);
                r.params["suppressed"] != prior
            }
            _ => !metadata && target.is_some() && created.is_none(),
        };
        if rebuild && (!joints.is_empty() || cmd == commands::MATE) {
            retire(&mut values, "motion.".into());
        }
        let assignment = |field: &str, value: &'a Value| {
            let path = format!("{}.{field}", r.id);
            let bindings = doc.bindings.range(path.clone()..);
            let expressions = bindings
                .take_while(|(k, _)| k.starts_with(&path))
                .filter_map(|(k, v)| {
                    let tail = &k[path.len()..];
                    (tail.is_empty() || tail.starts_with(['.', '['])).then_some(v.as_str())
                })
                .collect();
            Assignment { value, expressions }
        };
        let mut prefix = "";
        let name = |key| param(key).unwrap_or_default().trim();
        let (id, entity) = match (cmd, created.or(target)) {
            ("doc.set_title_block", _) => ("", "document.title_block".into()),
            (commands::CREATE_DRAWING_SHEET, _) => ("", format!("sheet.{:?}", name("name"))),
            (commands::ADD_DRAWING_VIEW, _) => {
                ("", format!("view.{:?}.{:?}", name("sheet"), name("view")))
            }
            (_, Some(id)) => (id, format!("feature.{id}")),
            _ => continue,
        };
        let mut owner = entity.clone();
        let constraints = &r.params["constraints"];
        let solving = constraints.as_array().is_some_and(|v| !v.is_empty());
        if solving {
            retire(&mut values, format!("{owner}.points"));
            retire(&mut values, format!("{owner}.arcs."));
        }
        // Projected solves include the stored dimensions, free solves replace them.
        let projections = values.get(&format!("{owner}.projections"));
        let links = projections.and_then(|a| a.value.as_array());
        let free = links.is_none_or(Vec::is_empty);
        if free && (solving || cmd == commands::DIMENSION) {
            values.remove(&format!("{owner}.width"));
            values.remove(&format!("{owner}.height"));
        }
        if free && solving {
            retire(&mut values, format!("{owner}.dimensions."));
        }
        let edge_keys = ["edge_ids", "seed_edge", "selector"];
        let recipe = || edge_keys.iter().all(|k| r.params[*k].is_null());
        // Replacements share a key. Relative operations keep their own identity
        // under the same owner, so deletion retires those operations too.
        match cmd {
            commands::MATE => {
                owner = format!("mate.{id}");
                let kind = &r.params["kind"];
                let field = match kind["kind"].as_str() {
                    Some("distance") => Some("value"),
                    Some("angle") => Some("degrees"),
                    Some("slider") => Some("offset"),
                    Some("revolute") => Some("angle"),
                    _ => None,
                };
                let child = r.params["child"]["entity"].as_str().map(canonical);
                joints.insert(id, (child, field.is_some()));
                if let Some(field) = field {
                    let path = format!("kind.{field}");
                    values.insert(format!("{owner}.value"), assignment(&path, &kind[field]));
                }
            }
            commands::SET_MATE_VALUE | commands::DRAG_DOF => {
                let drives = (Some(id), true);
                let mut drivers = joints.iter().filter(|(_, state)| **state == drives);
                let joint = match (joints.get(id), drivers.next(), drivers.next()) {
                    (None, Some((joint, _)), None) => Some(*joint),
                    (Some(_), _, _) => Some(id),
                    _ => None,
                };
                if let Some(joint) = joint.filter(|_| !r.params["value"].is_null()) {
                    let scalar = assignment("value", &r.params["value"]);
                    values.insert(format!("mate.{joint}.value"), scalar);
                    continue;
                }
                let child = joints.get(id).and_then(|j| j.0).unwrap_or(id);
                owner = format!("motion.{child}.{}", r.id);
            }
            commands::REMOVE_MATE => {
                joints.remove(id);
                retire(&mut values, format!("mate.{id}."));
                continue;
            }
            // A later recipe finish replaces all its fields, including omitted edges.
            commands::FILLET | "doc.fillet_four" if recipe() => {
                owner = format!("{owner}.{cmd}");
                retire(&mut values, format!("{owner}."));
            }
            commands::CREATE_DRAWING_SHEET | commands::ADD_DRAWING_VIEW => {
                retire(&mut values, format!("{owner}."))
            }
            "doc.place" => {
                retire(&mut values, format!("motion.{id}."));
                for axis in ["x", "y", "z", "spin", "tilt", "roll"] {
                    values.remove(&format!("{owner}.{axis}"));
                }
            }
            commands::DIMENSION => {
                let points = format!("{owner}.points");
                let vertices = values.get(&points).and_then(|a| a.value.as_array());
                let count = vertices.map_or(0, Vec::len) as u64;
                if let Some(i) = r.params["segment"].as_u64().filter(|&i| i < count) {
                    let end = (i + 1) % count;
                    values.remove(&format!("{points}.{end}"));
                    if values.remove(&format!("{owner}.arcs.{i}")).is_some() {
                        values.remove(&format!("{points}.{i}"));
                    }
                }
                owner = format!("{owner}.dimensions.{}", r.params["segment"]);
            }
            "doc.set_arc" => {
                let arcs = format!("{owner}.arcs.");
                let segment = || {
                    let points = values.get(&format!("{owner}.points"))?.value;
                    crate::sketch::outline_segment(
                        &Vec::deserialize(points).ok()?,
                        Deserialize::deserialize(&r.params["from"]).ok()?,
                        Deserialize::deserialize(&r.params["to"]).ok()?,
                    )
                };
                let key = if let Some(i) = segment() {
                    format!("{arcs}{i}")
                } else {
                    retire(&mut values, arcs.clone());
                    format!("{arcs}unknown")
                };
                values.insert(key, assignment("through", &r.params["through"]));
                continue;
            }
            "doc.set_params" => {
                prefix = "params.";
                if instances.contains_key(id) || params.get("quantity").is_some() {
                    values.remove(&format!("{owner}.name"));
                }
                if constraints.is_array() {
                    let list = assignment("constraints", constraints);
                    values.insert(format!("{owner}.constraints"), list);
                }
                if params.get("points").is_some() || params.get("dimensions").is_some() {
                    retire(&mut values, format!("{owner}.dimensions."));
                }
            }
            "doc.set_suppressed" | "doc.set_constraints" | "doc.set_title_block" => {}
            _ if recipe_target.is_some() => {}
            _ if !metadata && created.is_none() => owner = format!("{owner}.{}", r.id),
            _ => {}
        }
        let Some(fields) = params.as_object() else {
            continue;
        };
        for (field, v) in commands::recipe::recipe_writes(cmd, fields) {
            let path = format!("{prefix}{field}");
            let scope = if field == "name" { &entity } else { &owner };
            let key = format!("{scope}.{field}");
            if field == "arcs" || field == "points" {
                let stem = format!("{key}.");
                values.retain(|k, _| !k.starts_with(&stem));
                for (i, item) in v.as_array().into_iter().flatten().enumerate() {
                    let slot = format!("{path}[{i}]");
                    if field == "arcs" {
                        let arc = assignment(&format!("{slot}.through"), &item["through"]);
                        values.insert(format!("{stem}{}", item["after"]), arc);
                    } else {
                        values.insert(format!("{stem}{i}"), assignment(&slot, item));
                    }
                }
            }
            let omitted = (field == "name" || cmd == "doc.set_title_block") && v.is_null();
            if !matches!(field, "id" | "arcs") && !omitted {
                values.insert(key, assignment(&path, v));
            }
        }
    }
    Ok(values)
}

// Follow authored inputs so switching configurations is not mistaken for editing a formula.
fn dependencies(doc: &Document, expressions: &[&str]) -> Result<BTreeSet<String>, Conflict> {
    let mut names = BTreeSet::new();
    let mut pending = expressions.to_vec();
    while let Some(expression) = pending.pop() {
        let refs = crate::referenced_identifiers(expression);
        for name in refs.map_err(|e| conflict("inputs", &e.to_string()))? {
            if names.insert(name.clone()) {
                pending.extend(doc.parameters.get(&name).map(String::as_str));
            }
        }
    }
    Ok(names)
}

fn changed_input(base: &Document, side: &Document, name: &str) -> bool {
    let mut rows = base.configurations.keys().chain(side.configurations.keys());
    base.parameters.get(name) != side.parameters.get(name)
        || rows.any(|row| {
            let at = |doc: &Document| doc.configurations.get(row)?.parameters.get(name).copied();
            at(base) != at(side)
        })
}

/// Reconcile independent changes against a common ancestor, without renumbering
/// records or inferring the order of competing operations.
pub fn merge(base: &Document, ours: &Document, theirs: &Document) -> Result<Document, Conflict> {
    for doc in [ours, theirs] {
        if doc.id != base.id {
            return Err(conflict("! id", "different document identities"));
        }
        if doc.units != base.units {
            return Err(conflict("! units", "unit conversion required"));
        }
    }
    let docs = [base, ours, theirs];
    let [before, a, b] = docs.map(|d| d.program.iter().map(|r| r.id.as_str()).collect::<Vec<_>>());
    let sequence = choose("program.order", before, a, b)?;
    let original = authored_records(base)?;
    let left = authored_records(ours)?;
    let right = authored_records(theirs)?;
    let mut doc = base.clone();
    doc.name = choose("! name", &base.name, &ours.name, &theirs.name)?.clone();
    doc.layout = choose("! layout", base.layout, ours.layout, theirs.layout)?;
    doc.parameters = entries("! param", docs.map(|d| &d.parameters))?;
    doc.bindings = entries("! bind", docs.map(|d| &d.bindings))?;
    doc.configurations = entries("! config", docs.map(|d| &d.configurations))?;
    let [before, a, b] = docs.map(|d| &d.active_configuration);
    doc.active_configuration = choose("! active_config", before, a, b)?.clone();
    doc.links = choose("! link", &base.links, &ours.links, &theirs.links)?.clone();
    doc.anchors = choose("! anchor", &base.anchors, &ours.anchors, &theirs.anchors)?.clone();

    let record = |id| statement(id, [original.get(id), left.get(id), right.get(id)]);
    // Check deletions too, even though they are absent from the chosen order.
    let mut removed: BTreeSet<_> = original.keys().copied().collect();
    doc.program.clear();
    for id in sequence {
        removed.remove(id);
        doc.program.extend(record(id)?);
    }
    for id in removed {
        record(id)?;
    }
    let original = assignments(base, base.program.iter().map(|r| &original[r.id.as_str()]))?;
    let left = assignments(ours, ours.program.iter().map(|r| &left[r.id.as_str()]))?;
    let right = assignments(theirs, theirs.program.iter().map(|r| &right[r.id.as_str()]))?;
    let actual = assignments(&doc, doc.program.iter())?;
    let keys = left.keys().chain(right.keys()).chain(actual.keys());
    for key in keys.collect::<BTreeSet<_>>() {
        let expected = choose(key, original.get(key), left.get(key), right.get(key))?;
        if actual.get(key) != expected {
            return Err(conflict(key, "a later assignment would hide an edit"));
        }
        // A binding can keep its name while another formula drops an input.
        let retained = dependencies(&doc, expected.map_or(&[], |a| a.expressions.as_slice()))?;
        for (side, writes) in [(ours, &left), (theirs, &right)] {
            let Some(a) = writes.get(key) else { continue };
            for name in dependencies(side, &a.expressions)?.difference(&retained) {
                if changed_input(base, side, name) {
                    return Err(conflict(key, &format!("hidden edit to {name}")));
                }
            }
        }
    }
    doc.resolve_bindings()
        .map_err(|e| conflict("inputs", &e.to_string()))?;
    Ok(doc)
}

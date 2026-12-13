//! Three-way merge of authored engineering values. The caller must replay the
//! candidate against the actual kernel and linked files before writing it.
use crate::{Document, Record};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Conflict {
    pub target: String,
    pub reason: String,
}

impl Conflict {
    fn new(target: &str, reason: &str) -> Self {
        Self {
            target: target.into(),
            reason: reason.into(),
        }
    }
}

fn choose<T: PartialEq>(target: &str, base: T, ours: T, theirs: T) -> Result<T, Conflict> {
    if ours == theirs || theirs == base {
        Ok(ours)
    } else if ours == base {
        Ok(theirs)
    } else {
        Err(Conflict::new(target, "both sides changed this value"))
    }
}

fn entries<T: Clone + PartialEq>(
    path: &str,
    base: &BTreeMap<String, T>,
    ours: &BTreeMap<String, T>,
    theirs: &BTreeMap<String, T>,
) -> Result<BTreeMap<String, T>, Conflict> {
    let mut result = BTreeMap::new();
    for key in ours.keys().chain(theirs.keys()).collect::<BTreeSet<_>>() {
        if let Some(value) = choose(
            &format!("{path}.{key}"),
            base.get(key),
            ours.get(key),
            theirs.get(key),
        )? {
            result.insert(key.clone(), value.clone());
        }
    }
    Ok(result)
}

// Arrays are a single engineering value. Never splice vertices or selectors by index.
fn fields(
    path: &str,
    base: Option<&Value>,
    ours: Option<&Value>,
    theirs: Option<&Value>,
) -> Result<Option<Value>, Conflict> {
    if let Ok(value) = choose(path, base, ours, theirs) {
        return Ok(value.cloned());
    }
    let (Some(Value::Object(a)), Some(Value::Object(b))) = (ours, theirs) else {
        return Err(Conflict::new(
            path,
            "competing values or deletion against an edit",
        ));
    };
    let ancestor = match base {
        Some(Value::Object(object)) => Some(object),
        None => None,
        _ => return Err(Conflict::new(path, "the type of this value changed")),
    };
    let mut result = serde_json::Map::new();
    for key in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if let Some(v) = fields(
            &format!("{path}.{key}"),
            ancestor.and_then(|m| m.get(key)),
            a.get(key),
            b.get(key),
        )? {
            result.insert(key.clone(), v);
        }
    }
    Ok(Some(Value::Object(result)))
}

fn statement(
    id: &str,
    base: Option<&Record>,
    ours: Option<&Record>,
    theirs: Option<&Record>,
) -> Result<Option<Record>, Conflict> {
    if let Ok(value) = choose(id, base, ours, theirs) {
        return Ok(value.cloned());
    }
    let (Some(a), Some(b)) = (ours, theirs) else {
        return Err(Conflict::new(
            id,
            "one side removed a statement edited by the other",
        ));
    };
    // Two interactive edits can append the same next history id. Only combine
    // assignments to the same existing feature, never two new feature identities.
    if base.is_none() && (a.command != "doc.set_params" || a.params.get("id").is_none()) {
        return Err(Conflict::new(
            id,
            "both branches created a different statement with this id",
        ));
    }
    let same_target = |r: &Record| {
        r.command == a.command
            && r.resolved == a.resolved
            && r.params.get("id") == a.params.get("id")
    };
    if !same_target(b) || base.is_some_and(|r| !same_target(r)) {
        return Err(Conflict::new(
            id,
            "the operation or its resolved target changed",
        ));
    }
    let mut result = a.clone();
    result.at = choose(
        &format!("{id}.source"),
        base.and_then(|r| r.at.clone()),
        a.at.clone(),
        b.at.clone(),
    )?;
    result.params = fields(
        id,
        base.map(|r| &r.params),
        Some(&a.params),
        Some(&b.params),
    )?
    .ok_or_else(|| Conflict::new(id, "missing statement parameters"))?;
    Ok(Some(result))
}

fn order(doc: &Document) -> Vec<&str> {
    doc.program.iter().map(|r| r.id.as_str()).collect()
}

// A saved record carries the last evaluated numbers. Compare the expressions
// that own those fields instead, including bound coordinates inside arrays.
fn authored_records(doc: &Document) -> Result<BTreeMap<&str, Record>, Conflict> {
    let mut records: BTreeMap<_, _> = doc
        .program
        .iter()
        .map(|r| (r.id.as_str(), r.clone()))
        .collect();
    for (target, expr) in &doc.bindings {
        let (id, path) = crate::parse_binding_target(target)
            .ok_or_else(|| Conflict::new(target, "invalid binding target"))?;
        let record = records
            .get_mut(id)
            .ok_or_else(|| Conflict::new(target, "missing bound statement"))?;
        let slot = crate::expression::binding_slot(record, path)
            .map_err(|e| Conflict::new(target, &e.to_string()))?;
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

fn assignments<'a>(
    doc: &'a Document,
    records: impl Iterator<Item = &'a Record>,
) -> BTreeMap<String, Assignment<'a>> {
    let mut values = BTreeMap::new();
    for record in records {
        let resolved = |role| {
            record
                .resolved
                .get(role)
                .and_then(|ids| ids.first())
                .map(String::as_str)
        };
        let target = || record.params["id"].as_str().or_else(|| resolved("target"));
        // Only replacements write over previous state. Offsets, cuts and
        // other compositional operations with a target remain separate.
        let (id, params, prefix) = match record.command.as_str() {
            "doc.set_params" => (target(), &record.params["params"], "params."),
            "doc.place"
            | "doc.rename_feature"
            | "doc.set_feature"
            | "doc.set_hidden"
            | "doc.set_suppressed"
            | "doc.set_constraints"
            | crate::commands::SET_MATE_VALUE => (target(), &record.params, ""),
            _ => (
                resolved("created").or_else(|| {
                    (record.at.is_some() && resolved("target").is_none())
                        .then_some(record.id.as_str())
                }),
                &record.params,
                "",
            ),
        };
        let (Some(target), Some(params)) = (id, params.as_object()) else {
            continue;
        };
        // A placement replaces the complete pose. Omitted axes reset to zero.
        if record.command == "doc.place" {
            for axis in ["x", "y", "z", "spin", "tilt", "roll"] {
                values.remove(&format!("{target}.{axis}"));
            }
        }
        for (name, value) in params {
            if name == "id" {
                continue;
            }
            // A recipe update replaces the entire value, including a sketch's
            // points or holes. Only declared bindings are expressions.
            let path = format!("{}.{prefix}{name}", record.id);
            let expressions = doc
                .bindings
                .range(path.clone()..)
                .take_while(|(key, _)| key.starts_with(&path))
                .filter(|(key, _)| {
                    matches!(key.as_bytes().get(path.len()), None | Some(b'.' | b'['))
                })
                .map(|(_, expr)| expr.as_str())
                .collect();
            values.insert(
                format!("{target}.{name}"),
                Assignment { value, expressions },
            );
        }
    }
    values
}

// Follow authored dependencies, including overrides in inactive configurations.
// Comparing just the evaluated number would confuse a configuration switch with
// a source edit and reject independent changes to the operands of one formula.
fn dependencies(doc: &Document, expressions: &[&str]) -> Result<BTreeSet<String>, Conflict> {
    let mut names = BTreeSet::new();
    let mut pending = expressions.to_vec();
    while let Some(expression) = pending.pop() {
        for name in crate::referenced_identifiers(expression)
            .map_err(|e| Conflict::new("inputs", &e.to_string()))?
        {
            if names.insert(name.clone())
                && let Some(input) = doc.parameters.get(&name)
            {
                pending.push(input);
            }
        }
    }
    Ok(names)
}

fn changed_input(base: &Document, side: &Document, name: &str) -> bool {
    base.parameters.get(name) != side.parameters.get(name)
        || base
            .configurations
            .keys()
            .chain(side.configurations.keys())
            .any(|row| {
                let at =
                    |doc: &Document| doc.configurations.get(row)?.parameters.get(name).copied();
                at(base) != at(side)
            })
}

/// Reconcile independent changes against a common ancestor, without renumbering
/// records or inferring the order of competing operations.
pub fn merge(base: &Document, ours: &Document, theirs: &Document) -> Result<Document, Conflict> {
    for doc in [ours, theirs] {
        if doc.id != base.id {
            return Err(Conflict::new("! id", "different document identities"));
        }
        if doc.units != base.units {
            return Err(Conflict::new(
                "! units",
                "a unit change needs an explicit conversion",
            ));
        }
    }
    let sequence = choose("program.order", order(base), order(ours), order(theirs))?;
    let (original, left, right) = (
        authored_records(base)?,
        authored_records(ours)?,
        authored_records(theirs)?,
    );
    let mut doc = base.clone();
    doc.name = choose("! name", &base.name, &ours.name, &theirs.name)?.clone();
    doc.layout = choose("! layout", base.layout, ours.layout, theirs.layout)?;
    doc.parameters = entries(
        "! param",
        &base.parameters,
        &ours.parameters,
        &theirs.parameters,
    )?;
    doc.bindings = entries("! bind", &base.bindings, &ours.bindings, &theirs.bindings)?;
    doc.configurations = entries(
        "! config",
        &base.configurations,
        &ours.configurations,
        &theirs.configurations,
    )?;
    doc.active_configuration = choose(
        "! active_config",
        &base.active_configuration,
        &ours.active_configuration,
        &theirs.active_configuration,
    )?
    .clone();
    doc.links = choose("! link", &base.links, &ours.links, &theirs.links)?.clone();
    doc.anchors = choose("! anchor", &base.anchors, &ours.anchors, &theirs.anchors)?.clone();

    let mut merged = BTreeMap::new();
    for id in original
        .keys()
        .chain(left.keys())
        .chain(right.keys())
        .copied()
        .collect::<BTreeSet<_>>()
    {
        if let Some(r) = statement(id, original.get(id), left.get(id), right.get(id))? {
            merged.insert(id, r);
        }
    }
    doc.program = sequence
        .into_iter()
        .filter_map(|id| merged.remove(id))
        .collect();
    if !merged.is_empty() {
        return Err(Conflict::new(
            "program.order",
            "a statement has no agreed position",
        ));
    }
    let original = assignments(base, base.program.iter().map(|r| &original[r.id.as_str()]));
    let left = assignments(ours, ours.program.iter().map(|r| &left[r.id.as_str()]));
    let right = assignments(theirs, theirs.program.iter().map(|r| &right[r.id.as_str()]));
    let expected = entries("feature", &original, &left, &right)?;
    // A binding can keep its name while a formula upstream stops using
    // another author's input. Compare each author's graph with the candidate.
    for (side, assignments) in [(ours, &left), (theirs, &right)] {
        for (key, assignment) in assignments {
            if assignment.expressions.is_empty() {
                continue;
            }
            let retained = match expected.get(key) {
                Some(next) => dependencies(&doc, &next.expressions)?,
                None => BTreeSet::new(),
            };
            for name in dependencies(side, &assignment.expressions)?.difference(&retained) {
                if changed_input(base, side, name) {
                    return Err(Conflict::new(
                        &format!("feature.{key}"),
                        &format!("assignment would hide an edit to {name}"),
                    ));
                }
            }
        }
    }
    let actual = assignments(&doc, doc.program.iter());
    if let Some(key) = expected
        .keys()
        .chain(actual.keys())
        .find(|key| expected.get(*key) != actual.get(*key))
    {
        return Err(Conflict::new(
            &format!("feature.{key}"),
            "a later assignment would hide an edit",
        ));
    }
    doc.resolve_bindings()
        .map_err(|e| Conflict::new("inputs", &e.to_string()))?;
    Ok(doc)
}

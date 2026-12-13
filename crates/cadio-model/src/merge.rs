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

fn records(doc: &Document) -> BTreeMap<&str, &Record> {
    doc.program.iter().map(|r| (r.id.as_str(), r)).collect()
}

// A source edit and an appended inspector edit can write the same dimension
// under different record IDs. Compare the final assignment in each branch.
fn dimensions(doc: &Document) -> BTreeMap<String, Value> {
    let mut values = BTreeMap::new();
    for record in &doc.program {
        let (target, params) = if record.command == "doc.set_params" {
            (record.params["id"].as_str(), &record.params["params"])
        } else {
            let created = record
                .resolved
                .get("created")
                .and_then(|ids| ids.first())
                .map(String::as_str);
            (
                created.or_else(|| record.at.as_ref().map(|_| record.id.as_str())),
                &record.params,
            )
        };
        let (Some(target), Some(params)) = (target, params.as_object()) else {
            continue;
        };
        for (name, value) in params {
            let key = format!("{target}.{name}");
            let binding = doc.bindings.get(&format!("{}.{name}", record.id));
            if let Some(expr) = binding {
                values.insert(key, serde_json::json!({"expression":expr}));
            } else if value.is_number() {
                values.insert(key, value.clone());
            }
        }
    }
    values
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
    let (original, left, right) = (records(base), records(ours), records(theirs));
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
        if let Some(r) = statement(
            id,
            original.get(id).copied(),
            left.get(id).copied(),
            right.get(id).copied(),
        )? {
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
    let expected = entries(
        "feature",
        &dimensions(base),
        &dimensions(ours),
        &dimensions(theirs),
    )?;
    if dimensions(&doc) != expected {
        return Err(Conflict::new(
            "program.order",
            "a later assignment would hide an edit",
        ));
    }
    doc.clone()
        .resolve_bindings()
        .map_err(|e| Conflict::new("inputs", &e.to_string()))?;
    Ok(doc)
}

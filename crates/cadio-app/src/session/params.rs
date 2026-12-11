//! Parameter rows for the feature being built.
//!
//! A row is derived from the schema of the command that sets the parameter:
//! its name, its kind and its range come from the command, not from a form
//! someone wrote by hand next to it. The current value comes from the pending
//! feature, so the panel and an agent calling the command see the same numbers.

use serde_json::Value;

use super::{Command, Feature, Pending, Registry};

/// The commands whose parameters a person may edit on a committed body.
/// A fixture body has one number and no recipe.
const FIXTURE_EDITORS: [&str; 1] = ["doc.set_feature"];
/// Where a body sits is recorded by `doc.place` for every kind of body.
const PLACEMENT_EDITOR: [&str; 1] = ["doc.place"];
const FILLET_EDITOR: [&str; 1] = ["doc.fillet"];

/// One editable number, described by the command that accepts it.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamRow {
    /// The command that sets this parameter.
    pub command: &'static str,
    /// The parameter's name in that command's schema.
    pub key: String,
    /// Human wording, taken from the schema's title or description when it has
    /// one and the key otherwise.
    pub label: String,
    pub min: f32,
    pub max: f32,
    /// The value the feature currently has.
    pub value: f32,
    /// Parameters the row sends unchanged, so the command knows which feature it
    /// is editing. While a feature is being built it names the parameter.
    pub base: Value,
    /// The name the value is sent under: the parameter's own key, or `value` for
    /// the generic pending setter.
    pub value_key: String,
    /// The parameter that carries a group of parameters, when the command takes
    /// its numbers nested rather than flat. `doc.set_params` is the case: it takes
    /// `params: { width, height, ... }`, so one row edits one key inside it.
    pub group: Option<&'static str>,
    /// The words a row offers instead of a number, when the parameter is a choice
    /// rather than a quantity. A choice row is a chip you click, not a bar you drag.
    pub choices: Option<&'static [&'static str]>,
    /// Which of those words the feature currently has.
    pub word: Option<String>,
}

impl ParamRow {
    /// Whether the range is wide enough that a linear bar wastes most of itself
    /// on numbers nobody uses.
    fn logarithmic(&self) -> bool {
        self.min > 0.0 && self.max / self.min > 10.0
    }

    /// Where the value sits between the ends of its range, clamped to 0..=1.
    ///
    /// A wide positive range is spread logarithmically, so a bar of a hundred
    /// pixels still lets a person pick 0.5 as well as 12.
    pub fn fraction(&self) -> f32 {
        if self.max <= self.min {
            return 0.0;
        }
        let fraction = if self.logarithmic() {
            (self.value.max(self.min) / self.min).ln() / (self.max / self.min).ln()
        } else {
            (self.value - self.min) / (self.max - self.min)
        };
        fraction.clamp(0.0, 1.0)
    }

    /// The parameters this row sends when the value is `value`: whatever the
    /// command needs to find its target, plus the number being set.
    pub fn parameters(&self, value: f32) -> Value {
        let mut parameters = match self.base.clone() {
            Value::Object(object) => object,
            _ => serde_json::Map::new(),
        };
        match self.group {
            Some(group) => {
                // One key inside the group changes; the rest of the feature's
                // parameters travel with it so the command rebuilds with the same
                // shape it had.
                let mut grouped = parameters
                    .get(group)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                grouped.insert(self.key.clone(), serde_json::json!(value));
                parameters.insert(group.to_owned(), Value::Object(grouped));
            }
            None => {
                parameters.insert(self.value_key.clone(), serde_json::json!(value));
            }
        }
        Value::Object(parameters)
    }

    /// The parameters a choice row sends when its word is `word`.
    pub fn parameters_for_word(&self, word: &str) -> Value {
        let mut parameters = match self.base.clone() {
            Value::Object(object) => object,
            _ => serde_json::Map::new(),
        };
        match self.group {
            Some(group) => {
                let mut grouped = parameters
                    .get(group)
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                grouped.insert(self.key.clone(), serde_json::json!(word));
                parameters.insert(group.to_owned(), Value::Object(grouped));
            }
            None => {
                parameters.insert(self.value_key.clone(), serde_json::json!(word));
            }
        }
        Value::Object(parameters)
    }

    /// The value at a position along the row, for a drag to land on.
    pub fn value_at(&self, fraction: f32) -> f32 {
        let fraction = fraction.clamp(0.0, 1.0);
        if self.max <= self.min {
            return self.min;
        }
        if self.logarithmic() {
            self.min * (self.max / self.min).powf(fraction)
        } else {
            self.min + fraction * (self.max - self.min)
        }
    }
}

/// The rows a panel shows for the feature being built, in schema order.
///
/// Empty when nothing is being built, or when a parameter is not a number:
/// this panel only knows how to edit numbers, and a row it cannot edit would be
/// a control that does nothing.
pub fn pending_rows(registry: &Registry, pending: Option<&Pending>) -> Vec<ParamRow> {
    let Some(pending) = pending else {
        return Vec::new();
    };
    // The rows come from the command that will build the feature, so any
    // construction command gets a panel without the shell knowing which one.
    let Some(command) = registry
        .commands()
        .iter()
        .find(|command| command.id == pending.command)
    else {
        return Vec::new();
    };
    let schema = command.params_schema();
    let mut rows = Vec::new();
    for (key, value) in schema
        .get("properties")
        .and_then(Value::as_object)
        .map(|properties| properties.iter().collect::<Vec<_>>())
        .unwrap_or_default()
    {
        let (Some(min), Some(max)) = (
            value.get("minimum").and_then(Value::as_f64),
            value.get("maximum").and_then(Value::as_f64),
        ) else {
            continue;
        };
        let current = pending
            .params
            .get(key)
            .and_then(Value::as_f64)
            .unwrap_or(min);
        rows.push(ParamRow {
            command: "doc.set_pending_param",
            key: key.clone(),
            label: value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(key)
                .to_owned(),
            min: min as f32,
            max: max as f32,
            value: current as f32,
            base: serde_json::json!({ "key": key }),
            value_key: "value".to_owned(),
            group: None,
            choices: None,
            word: None,
        });
    }
    rows
}

/// The rows for a body in the document: how to change it, and where it sits.
///
/// A kernel-built feature is edited by its own recipe's parameters, because that
/// is what the feature keeps; a fixture has a size and nothing to rebuild. Both
/// get the placement rows, because moving a body is not re-modelling it.
pub fn feature_rows(registry: &Registry, feature: &Feature) -> Vec<ParamRow> {
    feature_rows_selected(registry, feature, None)
}

/// The same rows, told which of the body's edges are selected.
///
/// A fillet applies to the edges a person picked; with nothing picked it applies to all of
/// them, which is what a body's radius row means on its own.
pub fn feature_rows_selected(
    registry: &Registry,
    feature: &Feature,
    selected_edges: Option<Vec<usize>>,
) -> Vec<ParamRow> {
    // An occurrence is a place and a count, not a shape: the part it shows is edited on the
    // definition, so the only numbers it owns are where it sits.
    if feature.occurrence().is_some() {
        return placement_rows(registry, feature);
    }
    let mut rows = match feature.recipe.as_ref().zip(
        feature
            .recipe
            .as_ref()
            .and_then(|recipe| registry.commands().iter().find(|c| c.id == recipe.command)),
    ) {
        Some((recipe, command)) => rows(
            registry,
            &[command.id],
            recipe.params.clone(),
            &serde_json::json!({ "id": feature.id, "params": recipe.params }),
        )
        .into_iter()
        .map(|row| {
            // The recipe's schema names the numbers; the command that applies them
            // takes them under `params`.
            ParamRow {
                command: "doc.set_params",
                value_key: "params".to_owned(),
                group: Some("params"),
                ..row
            }
        })
        .collect(),
        None => rows(
            registry,
            &FIXTURE_EDITORS,
            serde_json::json!({ "size": feature.size }),
            &serde_json::json!({ "id": feature.id }),
        ),
    };
    // The shape's own numbers come first, then what was done to it, then where it sits:
    // a person reaching for a radius should not have to scroll past the position.
    rows.extend(dimension_rows(feature));
    rows.extend(top_fillet_rows(feature));
    rows.extend(four_edge_rows(feature));
    rows.extend(fillet_rows(registry, feature, selected_edges));
    rows.extend(choice_rows(registry, feature));
    rows.extend(placement_rows(registry, feature));
    rows
}

/// One radius row per segment of a drawn prism: each can round its own top edge.
///
/// Offered per segment because the command names one edge; a single "Fillet" row would have to
/// choose an edge for the person. A segment of an arc-bearing outline gets no row, because the
/// kernel refuses that outline and a control that always refuses is not a control.
fn top_fillet_rows(feature: &Feature) -> Vec<ParamRow> {
    let Some(recipe) = feature.recipe.as_ref() else {
        return Vec::new();
    };
    if recipe.command != "doc.create_profile" {
        return Vec::new();
    }
    let points = recipe
        .params
        .get("points")
        .and_then(serde_json::Value::as_array)
        .map(Vec::len)
        .unwrap_or(0);
    let has_arc = recipe
        .params
        .get("arcs")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|arcs| !arcs.is_empty());
    if has_arc || points < 3 {
        return Vec::new();
    }
    let current = feature.top_fillet.map(|fillet| fillet.radius);
    (0..points)
        .map(|segment| ParamRow {
            command: "doc.fillet_top",
            key: format!("top_radius:{segment}"),
            label: format!("Top {segment}"),
            min: 0.05,
            max: 50.0,
            value: current.unwrap_or(1.0) as f32,
            base: serde_json::json!({ "id": feature.id, "segment": segment }),
            value_key: "radius".to_owned(),
            group: None,
            choices: None,
            word: None,
        })
        .collect()
}

/// The row a box gets for rounding all four of its top edges.
///
/// One number, because the fillet is one radius on four edges: a box either has it or does not,
/// and the row's own value is the radius it has now. A feature that is not a box gets no row — a
/// control that always refuses is not a control.
fn four_edge_rows(feature: &Feature) -> Vec<ParamRow> {
    let Some(recipe) = feature.recipe.as_ref() else {
        return Vec::new();
    };
    if recipe.command != cadio_model::commands::CREATE_BODY {
        return Vec::new();
    }
    // Already filleted some other way: the command would refuse, so there is no row to move.
    if feature.top_fillet.is_some() || feature.fillet.is_some() {
        return Vec::new();
    }
    vec![ParamRow {
        command: "doc.fillet_four",
        key: "four_radius".to_owned(),
        label: "Four edges".to_owned(),
        min: 0.05,
        max: 50.0,
        value: feature.four_edge.unwrap_or(1.0) as f32,
        base: serde_json::json!({ "id": feature.id }),
        value_key: "radius".to_owned(),
        group: None,
        choices: None,
        word: None,
    }]
}

/// One row per segment of a drawn outline that a dimension can pull: a straight segment's
/// length, a half-turn arc's radius.
///
/// The number a row starts at is what the outline is now, so editing it is a change of that
/// number and not a guess. A segment the closure cannot drive — a general arc, whose radius
/// would also need its bulge — gets no row, and the command's own refusal is what a caller
/// reads if they ask anyway.
fn dimension_rows(feature: &Feature) -> Vec<ParamRow> {
    let Some(recipe) = feature.recipe.as_ref() else {
        return Vec::new();
    };
    if recipe.command != "doc.create_profile" {
        return Vec::new();
    }
    let points: Vec<[f64; 2]> = recipe
        .params
        .get("points")
        .and_then(serde_json::Value::as_array)
        .map(|points| {
            points
                .iter()
                .filter_map(|point| {
                    let pair = point.as_array()?;
                    Some([pair.first()?.as_f64()?, pair.get(1)?.as_f64()?])
                })
                .collect()
        })
        .unwrap_or_default();
    let arcs: Vec<(usize, [f64; 2])> = recipe
        .params
        .get("arcs")
        .and_then(serde_json::Value::as_array)
        .map(|arcs| {
            arcs.iter()
                .filter_map(|arc| {
                    let after = arc.get("after")?.as_u64()? as usize;
                    let through = arc.get("through")?.as_array()?;
                    Some((
                        after,
                        [through.first()?.as_f64()?, through.get(1)?.as_f64()?],
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
    let count = points.len();
    let mut rows = Vec::new();
    for segment in 0..count {
        let from = points[segment];
        let to = points[(segment + 1) % count];
        let reach = ((to[0] - from[0]).powi(2) + (to[1] - from[1]).powi(2)).sqrt();
        let bulge = arcs.iter().find(|(after, _)| *after == segment);
        let (kind, value) = match bulge {
            Some((_, through)) => {
                let arc = cadio_model::Segment::arc_through(
                    cadio_model::Point2::new(from[0], from[1]),
                    cadio_model::Point2::new(through[0], through[1]),
                    cadio_model::Point2::new(to[0], to[1]),
                );
                let half_turn = std::f64::consts::PI;
                match arc {
                    Ok(arc) if (arc.sweep().abs() - half_turn).abs() <= 1e-9 => {
                        ("radius", reach * 0.5)
                    }
                    _ => continue,
                }
            }
            None => ("length", reach),
        };
        rows.push(ParamRow {
            command: "doc.dimension",
            key: format!("{kind}:{segment}"),
            label: format!(
                "{} {segment}",
                if kind == "length" { "Length" } else { "Radius" }
            ),
            min: 0.05,
            max: 500.0,
            value: value as f32,
            base: serde_json::json!({
                "id": feature.id,
                "segment": segment,
                "kind": kind,
            }),
            value_key: "value".to_owned(),
            group: None,
            choices: None,
            word: None,
        });
    }
    rows
}

/// The fillet's radius, when the feature can carry one.
///
/// Offered even when there is no fillet yet, with the radius it would take: a panel that
/// only shows a control after the command has been run cannot be used to run it.
fn fillet_rows(
    registry: &Registry,
    feature: &Feature,
    selected_edges: Option<Vec<usize>>,
) -> Vec<ParamRow> {
    // A radius row is only offered for a body that knows how it was swept: a body a
    // boolean rebuilt has no profile to round, so offering the row would offer a refusal.
    let swept = feature
        .body
        .as_ref()
        .is_some_and(|body| body.sweep.is_some());
    if feature.recipe.is_none() || !swept {
        return Vec::new();
    }
    let radius = feature
        .fillet
        .as_ref()
        .map(|fillet| fillet.radius)
        .unwrap_or(2.0);
    let mut base = serde_json::json!({ "id": feature.id });
    if let Some(edges) = selected_edges {
        base["edges"] = serde_json::json!(edges);
    }
    let mut rows = rows(
        registry,
        &FILLET_EDITOR,
        serde_json::json!({ "radius": radius }),
        &base,
    );
    // The row is named after what it edits. A recipe can have its own `radius` —
    // `doc.cut_hole` does — so a bare `radius` would put two controls with the same name in
    // one panel, and a name that does not say which of them it is.
    for row in &mut rows {
        if row.value_key == "radius" {
            row.key = "fillet_radius".to_owned();
        }
    }
    rows
}

/// The words a parameter offers, when it takes a name rather than a number.
///
/// Kept here rather than read from the schema because a schema says "string" and the
/// set of words is what the control needs; the kernel parses the same three names.
const AXES: &[&str] = &["x", "y", "z"];

/// A row for a parameter that is a choice: the axis a body of revolution turns about.
///
/// Only offered when the feature's own recipe has that parameter, so a box is not
/// offered an axis it does not have.
fn choice_rows(registry: &Registry, feature: &Feature) -> Vec<ParamRow> {
    let Some(recipe) = feature.recipe.as_ref() else {
        return Vec::new();
    };
    let Some(command) = registry
        .commands()
        .iter()
        .find(|command| command.id == recipe.command)
    else {
        return Vec::new();
    };
    let schema = command.params_schema();
    if schema
        .get("properties")
        .and_then(|properties| properties.get("axis"))
        .and_then(|property| property.get("type"))
        .and_then(Value::as_str)
        != Some("string")
    {
        return Vec::new();
    }
    let current = recipe
        .params
        .get("axis")
        .and_then(Value::as_str)
        .unwrap_or("z")
        .to_owned();
    vec![ParamRow {
        command: "doc.set_params",
        key: "axis".to_owned(),
        label: "Axis".to_owned(),
        min: 0.0,
        max: (AXES.len() - 1) as f32,
        value: AXES.iter().position(|word| *word == current).unwrap_or(0) as f32,
        base: serde_json::json!({ "id": feature.id, "params": recipe.params }),
        value_key: "params".to_owned(),
        group: Some("params"),
        choices: Some(AXES),
        word: Some(current),
    }]
}

/// Where the body sits: one row per placement parameter, read from the command
/// that records it.
fn placement_rows(registry: &Registry, feature: &Feature) -> Vec<ParamRow> {
    let placement = feature.placement;
    // All six numbers, because a row is only offered when the value it would edit is
    // present: leaving tilt and roll out of the base is what made the panel unable to
    // set them — and what silently wiped them when another row was dragged.
    let current = serde_json::json!({
        "x": placement.x,
        "y": placement.y,
        "z": placement.z,
        "spin": placement.spin,
        "tilt": placement.tilt,
        "roll": placement.roll,
    });
    rows(
        registry,
        &PLACEMENT_EDITOR,
        current,
        &serde_json::json!({
            "id": feature.id,
            "x": placement.x,
            "y": placement.y,
            "z": placement.z,
            "spin": placement.spin,
            "tilt": placement.tilt,
            "roll": placement.roll,
        }),
    )
}

/// One row per numeric parameter of every editor command, in schema order.
///
/// A parameter that is not a number gets no row: this panel only knows how to
/// edit numbers, and a control it cannot drive would be a lie.
fn rows(
    registry: &Registry,
    editors: &[&'static str],
    values: Value,
    base: &Value,
) -> Vec<ParamRow> {
    let mut rows = Vec::new();
    for id in editors {
        let Some(command) = registry.commands().iter().find(|command| command.id == *id) else {
            continue;
        };
        let schema = command.params_schema();
        let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
            continue;
        };
        for (key, property) in properties {
            if property.get("type").and_then(Value::as_str) != Some("number") {
                continue;
            }
            let Some(value) = values.get(key).and_then(Value::as_f64) else {
                continue;
            };
            rows.push(ParamRow {
                command: command.id,
                key: key.clone(),
                label: property_label(key, property),
                min: number(property, "minimum").unwrap_or(0.0),
                max: number(property, "maximum").unwrap_or(1.0),
                value: value as f32,
                base: base.clone(),
                // A flat command names its number by the same key the schema
                // does; the nesting editor overwrites this below.
                value_key: key.clone(),
                group: None,
                choices: None,
                word: None,
            });
        }
    }
    rows
}

fn number(property: &Value, key: &str) -> Option<f32> {
    property.get(key).and_then(Value::as_f64).map(|n| n as f32)
}

fn property_label(key: &str, property: &Value) -> String {
    // The title is the row's wording; the description is a sentence for whoever
    // reads the schema, too long for a 258 px panel.
    property
        .get("title")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let mut label = key.replace('_', " ");
            if let Some(first) = label.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            label
        })
}

/// The range a numeric parameter declares in its own schema.
pub fn declared_range(registry: &Registry, command_id: &str, key: &str) -> Option<(f32, f32)> {
    let command = registry
        .commands()
        .iter()
        .find(|command| command.id == command_id)?;
    let schema = command.params_schema();
    let property = schema.get("properties")?.get(key)?;
    Some((number(property, "minimum")?, number(property, "maximum")?))
}

/// How a task card presents one command parameter to a person.
#[derive(Clone, Debug, PartialEq)]
pub enum TaskFieldKind {
    /// One feature identity picked from the document or selection.
    Entity { slot: usize, optional: bool },
    /// Multiple feature identities read from the selection.
    EntityList,
    /// A numeric quantity (continuous float or whole integer).
    Number { integer: bool, row: ParamRow },
    /// A closed set of words (or a boolean toggle).
    Choice { boolean: bool, row: ParamRow },
    /// Free text or a filesystem path.
    Text {
        value: String,
        is_path: bool,
        optional: bool,
    },
}

/// One schema-derived field on a command task card.
#[derive(Clone, Debug, PartialEq)]
pub struct TaskField {
    pub key: String,
    pub label: String,
    pub required: bool,
    pub kind: TaskFieldKind,
}

const BOOLEAN_WORDS: &[&str] = &["false", "true"];
const COMBINE_OPERATIONS: &[&str] = &["union", "removal", "intersection"];
const BOOLEAN_OPERATIONS: &[&str] = &["union", "difference", "intersection"];
const PLANES: &[&str] = &["xy", "xz", "yz"];
const DIMENSION_KINDS: &[&str] = &["length", "radius"];
const UNITS: &[&str] = &["mm", "cm", "m", "in"];
const NAMED_VIEWS: &[&str] = &["front", "top", "right", "iso"];
const DISPLAY_STYLES: &[&str] = &["shaded", "shaded_edges", "wireframe", "see_through"];
const PICK_FILTERS: &[&str] = &["faces", "edges", "both"];

fn schema_required(schema: &Value) -> Vec<&str> {
    schema
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

fn schema_has_type(property: &Value, expected: &str) -> bool {
    match property.get("type") {
        Some(Value::String(kind)) => kind == expected,
        Some(Value::Array(kinds)) => kinds.iter().any(|kind| kind.as_str() == Some(expected)),
        _ => false,
    }
}

fn schema_is_nullable(property: &Value) -> bool {
    matches!(
        property.get("type"),
        Some(Value::Array(kinds)) if kinds.iter().any(|kind| kind.as_str() == Some("null"))
    )
}

fn entity_slot(key: &str) -> Option<usize> {
    match key {
        "id" | "definition" | "target" | "a" | "on" => Some(0),
        "b" | "tool" => Some(1),
        _ => None,
    }
}

fn closed_choices(command_id: &str, key: &str) -> Option<&'static [&'static str]> {
    match (command_id, key) {
        (_, "open") => Some(cadio_model::commands::OPEN_FACES),
        ("doc.combine", "operation") => Some(COMBINE_OPERATIONS),
        (_, "operation") => Some(BOOLEAN_OPERATIONS),
        (_, "axis") => Some(AXES),
        (_, "plane") => Some(PLANES),
        (_, "kind") => Some(DIMENSION_KINDS),
        (_, "unit") => Some(UNITS),
        ("view.named", "name") => Some(NAMED_VIEWS),
        ("view.style", "style") => Some(DISPLAY_STYLES),
        (_, "filter") => Some(PICK_FILTERS),
        _ => None,
    }
}

fn default_choice_word(
    command_id: &str,
    key: &str,
    choices: &'static [&'static str],
) -> &'static str {
    match (command_id, key) {
        (_, "open") => "top",
        ("doc.combine", "operation") => "removal",
        (_, "operation") => "difference",
        (_, "axis") => "z",
        (_, "plane") => "xy",
        (_, "kind") => "length",
        (_, "unit") => "mm",
        ("view.named", "name") => "front",
        ("view.style", "style") => "shaded_edges",
        (_, "filter") => "both",
        _ => choices[0],
    }
}

fn fallback_range(key: &str) -> (f32, f32) {
    match key {
        "x" | "y" | "z" | "at" => (-500.0, 500.0),
        "spin" | "tilt" | "roll" => (-360.0, 360.0),
        "segment" | "index" => (0.0, 100.0),
        "quantity" => (1.0, 100.0),
        _ => (0.05, 200.0),
    }
}

fn active_feature_ids(features: &[Feature]) -> Vec<String> {
    let primary: Vec<String> = features
        .iter()
        .filter(|feature| !feature.suppressed && !feature.hidden && feature.geometry)
        .map(|feature| feature.id.clone())
        .collect();
    if !primary.is_empty() {
        return primary;
    }
    let unsuppressed: Vec<String> = features
        .iter()
        .filter(|feature| !feature.suppressed)
        .map(|feature| feature.id.clone())
        .collect();
    if !unsuppressed.is_empty() {
        return unsuppressed;
    }
    features.iter().map(|feature| feature.id.clone()).collect()
}

fn default_task_value(
    command_id: &str,
    key: &str,
    property: &Value,
    is_required: bool,
    feature_count: usize,
) -> Option<Value> {
    // Named defaults come first; `open` is `Option<String>` in Rust yet defaults to `"top"`.
    match key {
        "open" => return Some(serde_json::json!("top")),
        "operation" => {
            return Some(serde_json::json!(if command_id == "doc.combine" {
                "removal"
            } else {
                "difference"
            }));
        }
        "axis" => return Some(serde_json::json!("z")),
        "wall" => return Some(serde_json::json!(2.0)),
        "radius" => {
            return Some(serde_json::json!(
                if command_id == cadio_model::commands::FILLET {
                    2.0
                } else {
                    1.0
                }
            ));
        }
        "declared" => return Some(serde_json::json!(0.0)),
        "tolerance" => return Some(serde_json::json!(0.05)),
        "quantity" => return Some(serde_json::json!(1)),
        "index" => return Some(serde_json::json!(feature_count)),
        "angle" => return Some(serde_json::json!(360.0)),
        "inner" => return Some(serde_json::json!(1.0)),
        "outer" => return Some(serde_json::json!(3.0)),
        "height" if !schema_has_type(property, "integer") => return Some(serde_json::json!(30.0)),
        "width" if !schema_has_type(property, "integer") => return Some(serde_json::json!(20.0)),
        "below" => return Some(serde_json::json!(5.0)),
        "above" => return Some(serde_json::json!(5.0)),
        "binary" => return Some(serde_json::json!(false)),
        _ => {}
    }

    // Omit optional nullable fields (`path`, `name`, `plane`, `unit`, `edges`, etc.) so
    // `Option<T>` deserializes as `None` rather than `Some("")`.
    if schema_is_nullable(property) {
        return None;
    }
    if schema_has_type(property, "boolean") {
        return Some(serde_json::json!(false));
    }
    if let Some(choices) = closed_choices(command_id, key) {
        return Some(serde_json::json!(default_choice_word(
            command_id, key, choices
        )));
    }
    if schema_has_type(property, "integer") {
        let min = number(property, "minimum").unwrap_or(0.0).ceil().max(0.0) as i64;
        return Some(serde_json::json!(min));
    }
    if schema_has_type(property, "number") {
        let value = match key {
            "length" => 40.0,
            "reach" => 5.0,
            "top" | "at" | "x" | "y" | "z" | "spin" | "tilt" | "roll" => 0.0,
            "depth" | "value" => 10.0,
            "size" => 1.0,
            _ if is_required => {
                let (fallback_min, fallback_max) = fallback_range(key);
                let min = number(property, "minimum").unwrap_or(fallback_min);
                let max = number(property, "maximum").unwrap_or(fallback_max);
                if min <= 0.0 && max >= 0.0 {
                    0.0
                } else {
                    f64::from(min)
                }
            }
            _ => return None,
        };
        return Some(serde_json::json!(value));
    }
    None
}

/// Seed initial task parameters for `command` from the current document and selection.
pub fn seed_task_params(
    command: &Command,
    features: &[Feature],
    selected_ids: &[String],
    selected_edges: Option<Vec<usize>>,
) -> Value {
    let schema = command.params_schema();
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Value::Object(serde_json::Map::new());
    };
    let required = schema_required(&schema);
    let mut map = serde_json::Map::new();

    let active_ids = active_feature_ids(features);
    let has_slot1 = properties.keys().any(|key| entity_slot(key) == Some(1));
    let slot0_id = selected_ids.first().cloned().or_else(|| {
        if has_slot1 {
            active_ids.first().cloned()
        } else {
            active_ids.last().cloned()
        }
    });
    let slot1_id = selected_ids.get(1).cloned().or_else(|| {
        active_ids
            .iter()
            .find(|id| slot0_id.as_deref() != Some(id.as_str()))
            .cloned()
    });

    for (key, property) in properties {
        let is_required = required.contains(&key.as_str());
        if key == "ids" && schema_has_type(property, "array") {
            map.insert(key.clone(), serde_json::json!(selected_ids));
            continue;
        }
        if command.id == cadio_model::commands::FILLET && key == "edges" {
            if let Some(ref edges) = selected_edges {
                map.insert(key.clone(), serde_json::json!(edges));
            }
            continue;
        }
        if let Some(slot) = entity_slot(key) {
            let candidate = if slot == 0 { &slot0_id } else { &slot1_id };
            if let Some(id) = candidate {
                map.insert(key.clone(), serde_json::json!(id));
            }
            continue;
        }
        if let Some(value) =
            default_task_value(command.id, key, property, is_required, features.len())
        {
            map.insert(key.clone(), value);
        }
    }

    Value::Object(map)
}

fn task_choice_row(
    key: &str,
    property: &Value,
    choices: &'static [&'static str],
    current: &str,
) -> ParamRow {
    let index = choices
        .iter()
        .position(|word| *word == current)
        .unwrap_or(0);
    ParamRow {
        command: "ui.task_param",
        key: key.to_owned(),
        label: property_label(key, property),
        min: 0.0,
        max: (choices.len().saturating_sub(1)) as f32,
        value: index as f32,
        base: serde_json::json!({ "key": key }),
        value_key: "value".to_owned(),
        group: None,
        choices: Some(choices),
        word: Some(current.to_owned()),
    }
}

fn task_number_row(key: &str, property: &Value, params: &Value) -> ParamRow {
    let (fallback_min, fallback_max) = fallback_range(key);
    let min = number(property, "minimum").unwrap_or(fallback_min);
    let max = number(property, "maximum").unwrap_or(fallback_max);
    let current = params
        .get(key)
        .and_then(Value::as_f64)
        .map(|value| value as f32)
        .unwrap_or_else(|| if min <= 0.0 && max >= 0.0 { 0.0 } else { min });
    ParamRow {
        command: "ui.task_param",
        key: key.to_owned(),
        label: property_label(key, property),
        min,
        max,
        value: current,
        base: serde_json::json!({ "key": key }),
        value_key: "value".to_owned(),
        group: None,
        choices: None,
        word: None,
    }
}

/// Inspect `command_id`'s parameter schema and produce ordered task card fields.
pub fn task_fields(registry: &Registry, command_id: &str, params: &Value) -> Vec<TaskField> {
    let Some(command) = registry.get(command_id) else {
        return Vec::new();
    };
    let schema = command.params_schema();
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Vec::new();
    };
    let required = schema_required(&schema);
    let mut fields = Vec::new();

    for (key, property) in properties {
        let is_required = required.contains(&key.as_str());
        let label = property_label(key, property);

        // Closed vocabularies are checked before scalar types because enum fields like
        // `view.named.name` emit `$ref` rather than `"type": "string"`.
        let kind = if key == "ids" && schema_has_type(property, "array") {
            TaskFieldKind::EntityList
        } else if let Some(slot) = entity_slot(key) {
            TaskFieldKind::Entity {
                slot,
                optional: !is_required,
            }
        } else if schema_has_type(property, "boolean") {
            let current = match params.get(key) {
                Some(Value::Bool(true)) => "true",
                Some(Value::String(word)) if word.eq_ignore_ascii_case("true") => "true",
                _ => "false",
            };
            TaskFieldKind::Choice {
                boolean: true,
                row: task_choice_row(key, property, BOOLEAN_WORDS, current),
            }
        } else if let Some(choices) = closed_choices(command_id, key) {
            let current = params
                .get(key)
                .and_then(Value::as_str)
                .filter(|word| !word.is_empty())
                .unwrap_or_else(|| default_choice_word(command_id, key, choices));
            TaskFieldKind::Choice {
                boolean: false,
                row: task_choice_row(key, property, choices, current),
            }
        } else if schema_has_type(property, "integer") {
            if schema_is_nullable(property) && params.get(key).is_none_or(Value::is_null) {
                continue;
            }
            TaskFieldKind::Number {
                integer: true,
                row: task_number_row(key, property, params),
            }
        } else if schema_has_type(property, "number") {
            if schema_is_nullable(property) && params.get(key).is_none_or(Value::is_null) {
                continue;
            }
            TaskFieldKind::Number {
                integer: false,
                row: task_number_row(key, property, params),
            }
        } else if schema_has_type(property, "string") {
            let value = params
                .get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let is_path =
                property.get("format").and_then(Value::as_str) == Some("path") || key == "path";
            TaskFieldKind::Text {
                value,
                is_path,
                optional: !is_required,
            }
        } else {
            continue;
        };

        fields.push(TaskField {
            key: key.clone(),
            label,
            required: is_required,
            kind,
        });
    }

    fields
}

/// Update one task parameter in `params`, coercing integers/booleans and pruning empty optional text.
pub fn set_task_param(
    registry: &Registry,
    command_id: &str,
    params: &mut Value,
    key: &str,
    raw: Value,
) {
    if !params.is_object() {
        *params = Value::Object(serde_json::Map::new());
    }
    let Some(map) = params.as_object_mut() else {
        return;
    };
    let Some(command) = registry.get(command_id) else {
        map.insert(key.to_owned(), raw);
        return;
    };
    let schema = command.params_schema();
    let Some(property) = schema
        .get("properties")
        .and_then(|properties| properties.get(key))
    else {
        map.insert(key.to_owned(), raw);
        return;
    };
    let is_required = schema_required(&schema).contains(&key);

    if schema_has_type(property, "integer") {
        let non_negative = property
            .get("minimum")
            .and_then(Value::as_f64)
            .is_some_and(|min| min >= 0.0);
        let parsed = match &raw {
            Value::Number(number) => number
                .as_i64()
                .or_else(|| number.as_f64().map(|value| value.round() as i64)),
            Value::String(text) => text.trim().parse::<f64>().ok().map(|v| v.round() as i64),
            _ => None,
        };
        if let Some(mut integer) = parsed {
            if non_negative {
                integer = integer.max(0);
            }
            map.insert(key.to_owned(), serde_json::json!(integer));
            return;
        }
    } else if schema_has_type(property, "boolean") {
        match &raw {
            Value::Bool(flag) => {
                map.insert(key.to_owned(), Value::Bool(*flag));
                return;
            }
            Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
                "true" => {
                    map.insert(key.to_owned(), Value::Bool(true));
                    return;
                }
                "false" => {
                    map.insert(key.to_owned(), Value::Bool(false));
                    return;
                }
                _ => {}
            },
            _ => {}
        }
    } else if !is_required && schema_has_type(property, "string") {
        let empty = match &raw {
            Value::String(text) => text.trim().is_empty(),
            Value::Null => true,
            _ => false,
        };
        if empty {
            map.remove(key);
            return;
        }
    }

    map.insert(key.to_owned(), raw);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::{Session, builtin};

    fn registry() -> Registry {
        Registry::new(builtin())
    }

    fn building() -> Session {
        let mut session = Session::new();
        session
            .begin_command(
                "doc.create_body",
                serde_json::json!({"width": 2.0, "height": 3.0, "below": 1.0, "above": 1.0}),
            )
            .expect("a feature starts");
        session
    }

    #[test]
    fn a_pending_feature_gets_one_row_per_numbered_parameter_of_its_command() {
        let session = building();
        let rows = pending_rows(&registry(), session.pending());
        let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        assert_eq!(keys, ["width", "height", "below", "above"], "{rows:?}");
        for row in &rows {
            assert_eq!(row.command, "doc.set_pending_param");
            assert_eq!(row.min, 0.05);
            assert_eq!(row.max, 200.0, "the range the command declares");
        }
        assert_eq!(rows[0].value, 2.0, "the row starts at the previewed value");
        assert_eq!(rows[0].label, "Width");
    }

    #[test]
    fn there_is_no_row_for_a_parameter_without_a_range() {
        // A name is not a number and a count without bounds cannot be dragged, so
        // the panel offers what it can actually drive.
        let mut session = Session::new();
        session
            .begin_command(
                "doc.create_cylinder",
                serde_json::json!({"radius": 1.0, "height": 3.0}),
            )
            .expect("a feature starts");
        let rows = pending_rows(&registry(), session.pending());
        assert_eq!(rows.len(), 2, "{rows:?}");
        assert!(rows.iter().all(|row| row.key != "name"));
    }

    #[test]
    fn no_pending_feature_means_no_rows() {
        let session = Session::new();
        assert!(pending_rows(&registry(), session.pending()).is_empty());
    }

    #[test]
    fn a_wide_range_is_spread_so_small_values_are_reachable() {
        let session = building();
        let row = pending_rows(&registry(), session.pending()).remove(0);
        // 2.0 of 0.05..=200 sits barely along a linear bar, and much further
        // along a logarithmic one.
        let linear = (2.0 - 0.05) / (200.0 - 0.05);
        assert!(row.fraction() > linear, "fraction was {}", row.fraction());
        for fraction in [0.0, 0.1, 0.5, 0.9, 1.0] {
            let value = row.value_at(fraction);
            assert!((row.min..=row.max).contains(&value));
            let round_trip = ParamRow {
                value,
                ..row.clone()
            };
            assert!(
                (round_trip.fraction() - fraction).abs() < 1e-3,
                "{fraction} -> {value} -> {}",
                round_trip.fraction()
            );
        }
        assert_eq!(row.value_at(-1.0), row.min, "clamped at the low end");
        assert_eq!(row.value_at(2.0), row.max, "clamped at the high end");
    }

    #[test]
    fn the_row_follows_the_preview() {
        let mut session = building();
        session
            .set_pending_param("width", serde_json::json!(4.0))
            .expect("the width previews");
        let rows = pending_rows(&registry(), session.pending());
        assert_eq!(rows[0].value, 4.0);
    }

    #[test]
    fn the_schema_and_the_model_agree_about_the_range() {
        // The panel offers what the schema declares; the model refuses what it cannot build. The two
        // sets of numbers are compared, not merely checked for being positive — a declared bound the
        // model does not enforce would invite a refusal, and an enforced bound the panel does not
        // declare would hide a value the model accepts.
        let registry = registry();
        let record = |key: &str, number: f32| {
            let mut params = serde_json::Map::new();
            for (name, value) in [
                ("width", 20.0_f64),
                ("height", 10.0),
                ("below", 5.0),
                ("above", 5.0),
            ] {
                params.insert(name.to_owned(), serde_json::json!(value));
            }
            params.insert(key.to_owned(), serde_json::json!(number as f64));
            cadio_model::commands::validate_record(
                cadio_model::commands::CREATE_BODY,
                &serde_json::Value::Object(params),
            )
        };
        for key in ["width", "height", "below", "above"] {
            let (min, max) = declared_range(&registry, cadio_model::commands::CREATE_BODY, key)
                .expect("the command declares its range");
            assert!(
                record(key, min).is_ok(),
                "{key} at its declared minimum {min} is refused: {:?}",
                record(key, min)
            );
            assert!(
                record(key, max).is_ok(),
                "{key} at its declared maximum {max} is refused: {:?}",
                record(key, max)
            );
            assert!(
                record(key, min - 0.01).is_err(),
                "{key} below its declared minimum {min} is accepted"
            );
            assert!(
                record(key, max + 0.01).is_err(),
                "{key} above its declared maximum {max} is accepted"
            );
        }
    }

    #[test]
    fn task_params_seed_fields_and_set_cover_core_commands() {
        let reg = registry();
        let mut session = Session::new();
        session
            .create_body(20.0, 10.0, 5.0, 5.0, None, None)
            .expect("first box");
        session
            .create_body(12.0, 12.0, 4.0, 4.0, None, None)
            .expect("second box");
        let features = session.features();

        // 1. doc.shell
        let shell_cmd = reg.get(cadio_model::commands::SHELL).unwrap();
        let mut shell_params = seed_task_params(shell_cmd, features, &["f1".to_owned()], None);
        assert_eq!(shell_params["id"], serde_json::json!("f1"));
        assert_eq!(shell_params["wall"], serde_json::json!(2.0));
        assert_eq!(shell_params["open"], serde_json::json!("top"));
        let parsed_shell: cadio_model::commands::ShellParams =
            serde_json::from_value(shell_params.clone()).expect("shell params deserialize");
        assert_eq!(parsed_shell.open.as_deref(), Some("top"));

        let shell_fields = task_fields(&reg, cadio_model::commands::SHELL, &shell_params);
        let shell_keys: Vec<&str> = shell_fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(shell_keys, ["id", "wall", "open"]);
        assert_eq!(
            shell_fields[0].kind,
            TaskFieldKind::Entity {
                slot: 0,
                optional: false
            }
        );
        match &shell_fields[1].kind {
            TaskFieldKind::Number { integer, row } => {
                assert!(!integer);
                assert_eq!(row.command, "ui.task_param");
                assert_eq!(row.min, 0.05);
                assert_eq!(row.max, 50.0);
                assert_eq!(row.value, 2.0);
            }
            other => panic!("expected number for wall, got {other:?}"),
        }
        match &shell_fields[2].kind {
            TaskFieldKind::Choice { boolean, row } => {
                assert!(!boolean);
                assert_eq!(row.choices, Some(cadio_model::commands::OPEN_FACES));
                assert_eq!(row.word.as_deref(), Some("top"));
            }
            other => panic!("expected choice for open, got {other:?}"),
        }
        set_task_param(
            &reg,
            cadio_model::commands::SHELL,
            &mut shell_params,
            "open",
            serde_json::json!("bottom"),
        );
        assert_eq!(shell_params["open"], serde_json::json!("bottom"));
        set_task_param(
            &reg,
            cadio_model::commands::SHELL,
            &mut shell_params,
            "open",
            serde_json::json!("  "),
        );
        assert!(shell_params.get("open").is_none());

        // 2. doc.fillet
        let fillet_cmd = reg.get(cadio_model::commands::FILLET).unwrap();
        let fillet_no_edges = seed_task_params(fillet_cmd, features, &["f1".to_owned()], None);
        assert_eq!(fillet_no_edges["id"], serde_json::json!("f1"));
        assert_eq!(fillet_no_edges["radius"], serde_json::json!(2.0));
        assert!(fillet_no_edges.get("edges").is_none());

        let fillet_with_edges =
            seed_task_params(fillet_cmd, features, &["f1".to_owned()], Some(vec![0, 2]));
        assert_eq!(fillet_with_edges["edges"], serde_json::json!([0, 2]));
        let parsed_fillet: cadio_model::commands::FilletParams =
            serde_json::from_value(fillet_with_edges.clone()).expect("fillet deserializes");
        assert_eq!(parsed_fillet.edges, Some(vec![0, 2]));
        let fillet_fields = task_fields(&reg, cadio_model::commands::FILLET, &fillet_with_edges);
        let fillet_keys: Vec<&str> = fillet_fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(fillet_keys, ["id", "tangent_chain", "radius"]);

        // 3. doc.fit
        let fit_cmd = reg.get(cadio_model::commands::FIT).unwrap();
        let fit_params =
            seed_task_params(fit_cmd, features, &["f1".to_owned(), "f2".to_owned()], None);
        assert_eq!(fit_params["a"], serde_json::json!("f1"));
        assert_eq!(fit_params["b"], serde_json::json!("f2"));
        assert_eq!(fit_params["declared"], serde_json::json!(0.0));
        assert_eq!(fit_params["tolerance"], serde_json::json!(0.05));
        let _: cadio_model::commands::FitParams =
            serde_json::from_value(fit_params.clone()).expect("fit deserializes");
        let fit_fields = task_fields(&reg, cadio_model::commands::FIT, &fit_params);
        let fit_keys: Vec<&str> = fit_fields.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(fit_keys, ["a", "b", "declared", "tolerance"]);
        assert_eq!(
            fit_fields[0].kind,
            TaskFieldKind::Entity {
                slot: 0,
                optional: false
            }
        );
        assert_eq!(
            fit_fields[1].kind,
            TaskFieldKind::Entity {
                slot: 1,
                optional: false
            }
        );

        // 4. doc.boolean
        let bool_cmd = reg.get(cadio_model::commands::BOOLEAN).unwrap();
        let bool_params = seed_task_params(bool_cmd, features, &[], None);
        assert_eq!(bool_params["a"], serde_json::json!("f1"));
        assert_eq!(bool_params["b"], serde_json::json!("f2"));
        assert_eq!(bool_params["operation"], serde_json::json!("difference"));
        let _: cadio_model::commands::BooleanParams =
            serde_json::from_value(bool_params.clone()).expect("boolean deserializes");
        let bool_fields = task_fields(&reg, cadio_model::commands::BOOLEAN, &bool_params);
        match &bool_fields[2].kind {
            TaskFieldKind::Choice { boolean, row } => {
                assert!(!boolean);
                assert_eq!(
                    row.choices,
                    Some(&["union", "difference", "intersection"][..])
                );
                assert_eq!(row.word.as_deref(), Some("difference"));
            }
            other => panic!("expected choice for operation, got {other:?}"),
        }

        // 5. doc.fillet_top (integer segment)
        let top_cmd = reg.get("doc.fillet_top").unwrap();
        let mut top_params = seed_task_params(top_cmd, features, &["f1".to_owned()], None);
        assert_eq!(top_params["id"], serde_json::json!("f1"));
        assert_eq!(top_params["segment"], serde_json::json!(0));
        assert_eq!(top_params["radius"], serde_json::json!(1.0));
        let top_fields = task_fields(&reg, "doc.fillet_top", &top_params);
        match &top_fields[1].kind {
            TaskFieldKind::Number { integer, row } => {
                assert!(*integer);
                assert_eq!(row.min, 0.0);
                assert_eq!(row.max, 100.0);
            }
            other => panic!("expected integer number for segment, got {other:?}"),
        }
        set_task_param(
            &reg,
            "doc.fillet_top",
            &mut top_params,
            "segment",
            serde_json::json!(2.7),
        );
        assert_eq!(top_params["segment"], serde_json::json!(3));
        set_task_param(
            &reg,
            "doc.fillet_top",
            &mut top_params,
            "segment",
            serde_json::json!(-1.4),
        );
        assert_eq!(top_params["segment"], serde_json::json!(0));

        // 6. doc.export_stl (boolean binary, optional path)
        let stl_cmd = reg.get("doc.export_stl").unwrap();
        let mut stl_params = seed_task_params(stl_cmd, features, &["f1".to_owned()], None);
        assert!(
            stl_params.get("path").is_none(),
            "optional path must be omitted"
        );
        assert_eq!(stl_params["binary"], serde_json::json!(false));
        let stl_fields = task_fields(&reg, "doc.export_stl", &stl_params);
        assert_eq!(
            stl_fields[0].kind,
            TaskFieldKind::Entity {
                slot: 0,
                optional: true
            }
        );
        assert_eq!(
            stl_fields[1].kind,
            TaskFieldKind::Text {
                value: String::new(),
                is_path: true,
                optional: true
            }
        );
        match &stl_fields[2].kind {
            TaskFieldKind::Choice { boolean, row } => {
                assert!(*boolean);
                assert_eq!(row.choices, Some(&["false", "true"][..]));
                assert_eq!(row.word.as_deref(), Some("false"));
            }
            other => panic!("expected boolean choice for binary, got {other:?}"),
        }
        set_task_param(
            &reg,
            "doc.export_stl",
            &mut stl_params,
            "binary",
            serde_json::json!("true"),
        );
        assert_eq!(stl_params["binary"], serde_json::json!(true));
        set_task_param(
            &reg,
            "doc.export_stl",
            &mut stl_params,
            "path",
            serde_json::json!("out.stl"),
        );
        assert_eq!(stl_params["path"], serde_json::json!("out.stl"));
        set_task_param(
            &reg,
            "doc.export_stl",
            &mut stl_params,
            "path",
            serde_json::json!("   "),
        );
        assert!(stl_params.get("path").is_none());

        // 7. doc.delete_features (EntityList) & view.named (closed enum) & doc.rollback (index)
        let del_cmd = reg.get("doc.delete_features").unwrap();
        let del_params =
            seed_task_params(del_cmd, features, &["f1".to_owned(), "f2".to_owned()], None);
        assert_eq!(del_params["ids"], serde_json::json!(["f1", "f2"]));
        let del_fields = task_fields(&reg, "doc.delete_features", &del_params);
        assert_eq!(del_fields[0].kind, TaskFieldKind::EntityList);

        let named_cmd = reg.get("view.named").unwrap();
        let named_params = seed_task_params(named_cmd, features, &[], None);
        let named_fields = task_fields(&reg, "view.named", &named_params);
        match &named_fields[0].kind {
            TaskFieldKind::Choice { boolean, row } => {
                assert!(!boolean);
                assert_eq!(row.choices, Some(&["front", "top", "right", "iso"][..]));
            }
            other => panic!("expected choice for view.named, got {other:?}"),
        }

        let rb_cmd = reg.get("doc.rollback").unwrap();
        let rb_params = seed_task_params(rb_cmd, features, &[], None);
        assert_eq!(rb_params["index"], serde_json::json!(2));
    }
}

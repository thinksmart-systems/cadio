//! Effective writes to an existing recipe. A machining command sets its own
//! defaults, whereas the inspector only overwrites the fields it supplies.

use serde_json::{Map, Value};
use std::sync::LazyLock;

pub const CUT_HOLE: &str = "doc.cut_hole";
pub const UNION_ROD: &str = "doc.union_rod";
pub const SET_PARAMS: &str = "doc.set_params";

pub fn default_hole_radius() -> f64 {
    4.0
}
pub fn default_reach() -> f64 {
    5.0
}

/// The execution and merge paths use the same fields. Borrow authored values
/// so a formula remains a formula until replay evaluates it.
pub fn recipe_writes<'a>(
    command: &str,
    params: &'a Map<String, Value>,
) -> Vec<(&'a str, &'a Value)> {
    static ZERO: LazyLock<Value> = LazyLock::new(|| 0.0.into());
    static RADIUS: LazyLock<Value> = LazyLock::new(|| default_hole_radius().into());
    static REACH: LazyLock<Value> = LazyLock::new(|| default_reach().into());
    let coordinate = |key| params.get(key).filter(|v| !v.is_null()).unwrap_or(&ZERO);
    let radius = params.get("radius").unwrap_or(&RADIUS);
    match command {
        CUT_HOLE => vec![
            ("radius", radius),
            ("hole_x", coordinate("hole_x")),
            ("hole_y", coordinate("hole_y")),
        ],
        UNION_ROD => vec![
            ("radius", radius),
            ("hole_x", &ZERO),
            ("hole_y", &ZERO),
            ("reach", params.get("reach").unwrap_or(&REACH)),
        ],
        _ => params.iter().map(|(key, v)| (key.as_str(), v)).collect(),
    }
}

pub fn apply_recipe_edit(command: &str, recipe: &mut Value, fields: &Value) -> Result<(), String> {
    let (Some(target), Some(update)) = (recipe.as_object_mut(), fields.as_object()) else {
        return Err("parameters must be an object".into());
    };
    for (key, value) in recipe_writes(command, update) {
        target.insert(key.into(), value.clone());
    }
    Ok(())
}

impl crate::Record {
    /// The target of a recorded recipe edit, resolved in the prefix preceding it.
    /// A missing identity must never turn an edit into a no-op during merge.
    pub fn recipe_target<'a>(
        &'a self,
        last: Option<&'a str>,
        canonical: impl Fn(&'a str) -> &'a str,
    ) -> Result<Option<&'a str>, String> {
        if !matches!(self.command.as_str(), CUT_HOLE | UNION_ROD | SET_PARAMS) {
            return Ok(None);
        }
        let named = match &self.params["id"] {
            Value::Null if self.command != SET_PARAMS => None,
            Value::String(id) => Some(canonical(id)),
            _ => return Err("expected a feature id".into()),
        };
        if let Some(targets) = self.resolved.get("target") {
            let [target] = targets.as_slice() else {
                return Err("expected exactly one recipe target".into());
            };
            let target = canonical(target);
            if let Some(id) = named
                && id != target
            {
                return Err(format!(
                    "feature `{id}` differs from recorded target `{target}`"
                ));
            }
            return Ok(Some(target));
        }
        named
            .or(last)
            .map(Some)
            .ok_or_else(|| "cannot determine the plate target".into())
    }
}

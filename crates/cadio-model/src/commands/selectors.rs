//! Validation helpers for semantic topology selector command parameters.

use crate::commands::{ShellParams, open_face};
use crate::selector::EdgeSelector;

impl ShellParams {
    /// Construct a shell parameter block targeting `open` with optional selector/face IDs unset.
    pub fn new(id: impl Into<String>, wall: f64, open: Option<String>) -> Self {
        Self {
            id: id.into(),
            wall,
            open,
            face_ids: None,
            selector: None,
        }
    }
}

pub(super) fn validate_shell(params: &ShellParams) -> Result<(), String> {
    if params.id.trim().is_empty() {
        return Err("a shell names the body it hollows, and this one names none".to_owned());
    }
    if !(params.wall.is_finite() && (0.05..=50.0).contains(&params.wall)) {
        return Err(format!(
            "`wall` is {}; a wall is between 0.05 and 50",
            params.wall
        ));
    }
    if let Some(selector) = &params.selector {
        if params.open.is_some() || params.face_ids.is_some() {
            return Err(
                "shell cannot combine `selector` with explicit `open` or `face_ids`".to_owned(),
            );
        }
        selector.validate()?;
    } else if params.face_ids.is_some() && params.open.is_some() {
        return Err("shell cannot combine `face_ids` with `open`".to_owned());
    } else if params.face_ids.is_none() {
        open_face(params.open.as_deref())?;
    }
    Ok(())
}

pub(super) fn validate_edge_selectors(
    what: &str,
    edges: Option<&[usize]>,
    edge_ids: Option<&[u64]>,
    seed_edge: Option<usize>,
    selector: Option<&EdgeSelector>,
    require_any: bool,
) -> Result<(), String> {
    if let Some(sel) = selector {
        if edges.is_some() || edge_ids.is_some() || seed_edge.is_some() {
            return Err(format!(
                "{what} cannot combine `selector` with explicit `edges`, `edge_ids`, or `seed_edge`"
            ));
        }
        sel.validate()?;
        return Ok(());
    }
    if let Some(edges) = edges
        && edges.is_empty()
        && edge_ids.is_none_or(<[u64]>::is_empty)
        && seed_edge.is_none()
    {
        return Err(format!("{what} `edges` must not be empty when provided"));
    }
    if let Some(ids) = edge_ids
        && ids.is_empty()
        && edges.is_none_or(<[usize]>::is_empty)
        && seed_edge.is_none()
    {
        return Err(format!("{what} `edge_ids` must not be empty when provided"));
    }
    if require_any && edges.is_none() && edge_ids.is_none() && seed_edge.is_none() {
        return Err(format!(
            "a {what} selects one or more edges, and this one selects none"
        ));
    }
    Ok(())
}

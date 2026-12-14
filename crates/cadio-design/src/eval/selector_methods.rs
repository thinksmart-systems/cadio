//! Tracked semantic selector values and selector-based `Part` DSL method evaluators.

use super::*;

/// A [`FaceQuery`] paired with tracked numeric expressions (for `coord_gt` / `coord_lt`)
/// keyed by their relative JSON path inside the serialized [`cadio_model::FaceSelector`].
#[derive(Clone, Debug)]
pub(super) struct TrackedFaceQuery {
    pub(super) query: FaceQuery,
    pub(super) fields: Vec<(String, TrackedScalar)>,
}

impl TrackedFaceQuery {
    pub(super) fn new(query: FaceQuery) -> Self {
        Self {
            query,
            fields: Vec::new(),
        }
    }

    pub(super) fn refine(
        self,
        next_query: FaceQuery,
        added_fields: Vec<(String, TrackedScalar)>,
    ) -> Self {
        let prev = self.query.into_selector();
        let next = next_query.into_selector();
        let fields = match (&prev, &next) {
            (cadio_model::FaceSelector::All, _) => added_fields,
            (
                cadio_model::FaceSelector::And {
                    selectors: prev_sels,
                },
                _,
            ) => {
                let mut out = self.fields;
                let offset = prev_sels.len();
                for (path, scalar) in added_fields {
                    out.push((format!("selectors[{offset}].{path}"), scalar));
                }
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                for (path, scalar) in added_fields {
                    out.push((format!("selectors[1].{path}"), scalar));
                }
                out
            }
        };
        Self {
            query: FaceQuery::from_selector(next),
            fields,
        }
    }

    pub(super) fn combine_and(self, other: TrackedFaceQuery) -> Self {
        let prev = self.query.clone().into_selector();
        let other_sel = other.query.clone().into_selector();
        let next_query = self.query.and(other_sel.clone());
        let fields = match prev {
            cadio_model::FaceSelector::All => other.fields,
            cadio_model::FaceSelector::And { selectors } => {
                let mut out = self.fields;
                let offset = selectors.len();
                append_flattened_fields(&other_sel, other.fields, offset, &mut out);
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                append_flattened_fields(&other_sel, other.fields, 1, &mut out);
                out
            }
        };
        Self {
            query: next_query,
            fields,
        }
    }

    pub(super) fn combine_or(self, other: TrackedFaceQuery) -> Self {
        let prev = self.query.clone().into_selector();
        let other_sel = other.query.clone().into_selector();
        let next_query = self.query.or(other_sel.clone());
        let fields = match prev {
            cadio_model::FaceSelector::Or { selectors } => {
                let mut out = self.fields;
                let offset = selectors.len();
                append_flattened_or_fields(&other_sel, other.fields, offset, &mut out);
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                append_flattened_or_fields(&other_sel, other.fields, 1, &mut out);
                out
            }
        };
        Self {
            query: next_query,
            fields,
        }
    }

    pub(super) fn negate(self) -> Self {
        let fields = self
            .fields
            .into_iter()
            .map(|(path, scalar)| (format!("selector.{path}"), scalar))
            .collect();
        Self {
            query: self.query.not(),
            fields,
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        for (rel, scalar) in &self.fields {
            push_scalar_field(&format!("{prefix}.{rel}"), scalar, active_loop, out);
        }
    }
}

/// An [`EdgeQuery`] paired with tracked numeric expressions (for `sharp`, `on_faces`, `between`)
/// keyed by their relative JSON path inside the serialized [`cadio_model::EdgeSelector`].
#[derive(Clone, Debug)]
pub(super) struct TrackedEdgeQuery {
    pub(super) query: EdgeQuery,
    pub(super) fields: Vec<(String, TrackedScalar)>,
}

impl TrackedEdgeQuery {
    pub(super) fn new(query: EdgeQuery) -> Self {
        Self {
            query,
            fields: Vec::new(),
        }
    }

    pub(super) fn refine(
        self,
        next_query: EdgeQuery,
        added_fields: Vec<(String, TrackedScalar)>,
    ) -> Self {
        let prev = self.query.into_selector();
        let next = next_query.into_selector();
        let fields = match (&prev, &next) {
            (cadio_model::EdgeSelector::All, _) => added_fields,
            (
                cadio_model::EdgeSelector::And {
                    selectors: prev_sels,
                },
                _,
            ) => {
                let mut out = self.fields;
                let offset = prev_sels.len();
                for (path, scalar) in added_fields {
                    out.push((format!("selectors[{offset}].{path}"), scalar));
                }
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                for (path, scalar) in added_fields {
                    out.push((format!("selectors[1].{path}"), scalar));
                }
                out
            }
        };
        Self {
            query: EdgeQuery::from_selector(next),
            fields,
        }
    }

    pub(super) fn combine_and(self, other: TrackedEdgeQuery) -> Self {
        let prev = self.query.clone().into_selector();
        let other_sel = other.query.clone().into_selector();
        let next_query = self.query.and(other_sel.clone());
        let fields = match prev {
            cadio_model::EdgeSelector::All => other.fields,
            cadio_model::EdgeSelector::And { selectors } => {
                let mut out = self.fields;
                let offset = selectors.len();
                append_flattened_edge_fields(&other_sel, other.fields, offset, &mut out);
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                append_flattened_edge_fields(&other_sel, other.fields, 1, &mut out);
                out
            }
        };
        Self {
            query: next_query,
            fields,
        }
    }

    pub(super) fn combine_or(self, other: TrackedEdgeQuery) -> Self {
        let prev = self.query.clone().into_selector();
        let other_sel = other.query.clone().into_selector();
        let next_query = self.query.or(other_sel.clone());
        let fields = match prev {
            cadio_model::EdgeSelector::Or { selectors } => {
                let mut out = self.fields;
                let offset = selectors.len();
                append_flattened_edge_or_fields(&other_sel, other.fields, offset, &mut out);
                out
            }
            _ => {
                let mut out: Vec<(String, TrackedScalar)> = self
                    .fields
                    .into_iter()
                    .map(|(path, scalar)| (format!("selectors[0].{path}"), scalar))
                    .collect();
                append_flattened_edge_or_fields(&other_sel, other.fields, 1, &mut out);
                out
            }
        };
        Self {
            query: next_query,
            fields,
        }
    }

    pub(super) fn negate(self) -> Self {
        let fields = self
            .fields
            .into_iter()
            .map(|(path, scalar)| (format!("selector.{path}"), scalar))
            .collect();
        Self {
            query: self.query.not(),
            fields,
        }
    }

    pub(super) fn push_fields(
        &self,
        prefix: &str,
        active_loop: Option<usize>,
        out: &mut Vec<FieldRecordEntry>,
    ) {
        for (rel, scalar) in &self.fields {
            push_scalar_field(&format!("{prefix}.{rel}"), scalar, active_loop, out);
        }
    }
}

fn shift_selector_index(path: &str, offset: usize) -> Option<String> {
    let rest = path.strip_prefix("selectors[")?;
    let (idx_str, tail) = rest.split_once(']')?;
    let idx: usize = idx_str.parse().ok()?;
    Some(format!("selectors[{}]{tail}", idx + offset))
}

fn append_flattened_fields(
    other_sel: &cadio_model::FaceSelector,
    fields: Vec<(String, TrackedScalar)>,
    offset: usize,
    out: &mut Vec<(String, TrackedScalar)>,
) {
    let is_and = matches!(other_sel, cadio_model::FaceSelector::And { .. });
    for (path, scalar) in fields {
        if is_and && let Some(shifted) = shift_selector_index(&path, offset) {
            out.push((shifted, scalar));
        } else {
            out.push((format!("selectors[{offset}].{path}"), scalar));
        }
    }
}

fn append_flattened_or_fields(
    other_sel: &cadio_model::FaceSelector,
    fields: Vec<(String, TrackedScalar)>,
    offset: usize,
    out: &mut Vec<(String, TrackedScalar)>,
) {
    let is_or = matches!(other_sel, cadio_model::FaceSelector::Or { .. });
    for (path, scalar) in fields {
        if is_or && let Some(shifted) = shift_selector_index(&path, offset) {
            out.push((shifted, scalar));
        } else {
            out.push((format!("selectors[{offset}].{path}"), scalar));
        }
    }
}

fn append_flattened_edge_fields(
    other_sel: &cadio_model::EdgeSelector,
    fields: Vec<(String, TrackedScalar)>,
    offset: usize,
    out: &mut Vec<(String, TrackedScalar)>,
) {
    let is_and = matches!(other_sel, cadio_model::EdgeSelector::And { .. });
    for (path, scalar) in fields {
        if is_and && let Some(shifted) = shift_selector_index(&path, offset) {
            out.push((shifted, scalar));
        } else {
            out.push((format!("selectors[{offset}].{path}"), scalar));
        }
    }
}

fn append_flattened_edge_or_fields(
    other_sel: &cadio_model::EdgeSelector,
    fields: Vec<(String, TrackedScalar)>,
    offset: usize,
    out: &mut Vec<(String, TrackedScalar)>,
) {
    let is_or = matches!(other_sel, cadio_model::EdgeSelector::Or { .. });
    for (path, scalar) in fields {
        if is_or && let Some(shifted) = shift_selector_index(&path, offset) {
            out.push((shifted, scalar));
        } else {
            out.push((format!("selectors[{offset}].{path}"), scalar));
        }
    }
}

impl EvalCtx<'_> {
    pub(super) fn eval_fillet_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let tracked = expect_tracked_edge_query(&args[2], arg_exprs[2].span(), self.source)?;
        let selector = tracked.query.clone().into_selector();
        let radius = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::Fillet(FilletParams {
            id: target.clone(),
            radius: radius.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .fillet_selected(&id, &target, selector, radius.value);
        let mut fields = self.scalar_fields(&[("radius", radius)], active_loop);
        tracked.push_fields("selector", active_loop, &mut fields);
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_chamfer_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let tracked = expect_tracked_edge_query(&args[2], arg_exprs[2].span(), self.source)?;
        let selector = tracked.query.clone().into_selector();
        let distance = expect_into_mm(&args[3], arg_exprs[3].span(), self.source)?;
        let cmd = Command::Chamfer(ChamferParams {
            id: target.clone(),
            distance: distance.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp
            .part
            .chamfer_selected(&id, &target, selector, distance.value);
        let mut fields = self.scalar_fields(&[("distance", distance)], active_loop);
        tracked.push_fields("selector", active_loop, &mut fields);
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_draft_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let tracked = expect_tracked_face_query(&args[2], arg_exprs[2].span(), self.source)?;
        let selector = tracked.query.clone().into_selector();
        let neutral_plane = expect_plane_ref(&args[3], arg_exprs[3].span(), self.source)?;
        let pull_direction = expect_direction_ref(&args[4], arg_exprs[4].span(), self.source)?;
        let angle_degrees = expect_scalar(&args[5], arg_exprs[5].span(), self.source)?;
        let cmd = Command::Draft(DraftParams {
            id: target.clone(),
            faces: Vec::new(),
            face_ids: None,
            neutral_plane: neutral_plane.to_plane_ref(),
            pull_direction: pull_direction.to_direction_ref(),
            angle_degrees: angle_degrees.value,
            unit: None,
            selector: Some(selector.clone()),
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp.part.draft_selected(
            &id,
            &target,
            selector,
            neutral_plane.to_plane_ref(),
            pull_direction.to_direction_ref(),
            angle_degrees.value,
        );
        let mut fields = Vec::new();
        neutral_plane.push_fields("neutral_plane", active_loop, &mut fields);
        pull_direction.push_fields("pull_direction", active_loop, &mut fields);
        push_scalar_field("angle_degrees", &angle_degrees, active_loop, &mut fields);
        tracked.push_fields("selector", active_loop, &mut fields);
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }

    pub(super) fn eval_shell_selected(
        &self,
        mut tp: TrackedPart,
        args: &[Value],
        arg_exprs: &syn::punctuated::Punctuated<syn::Expr, syn::Token![,]>,
        line: usize,
        span: Span,
    ) -> Result<Value, DslEvalError> {
        let active_loop = self.active_loop();
        let id = expect_str(&args[0], arg_exprs[0].span(), self.source)?;
        let target = expect_str(&args[1], arg_exprs[1].span(), self.source)?;
        let wall = expect_into_mm(&args[2], arg_exprs[2].span(), self.source)?;
        let tracked = expect_tracked_face_query(&args[3], arg_exprs[3].span(), self.source)?;
        let selector = tracked.query.clone().into_selector();
        let cmd = Command::Shell(ShellParams {
            id: target.clone(),
            wall: wall.value,
            selector: Some(selector.clone()),
            ..Default::default()
        });
        self.validate_cmd(&tp.part, &id, &cmd, span)?;
        tp.part = tp.part.shell_selected(&id, &target, wall.value, selector);
        let mut fields = self.scalar_fields(&[("wall", wall)], active_loop);
        tracked.push_fields("selector", active_loop, &mut fields);
        tp.feature_metas.push(FeatureMeta { line, fields });
        Ok(Value::Part(tp))
    }
}

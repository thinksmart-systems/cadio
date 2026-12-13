//! A patch replaces the document in one undoable operation using the reviewed proposal.
use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ApplyPatchParams {
    /// File holding the proposed document.
    #[schemars(extend("format" = "path"))]
    path: String,
    /// Explicitly allow replacing unsaved work.
    #[serde(default)]
    discard: bool,
    /// If supplied, only apply the proposal with this reviewed document digest.
    #[serde(default)]
    expected_digest: Option<String>,
}

pub(super) fn apply(
    ctx: &mut CallCtx<'_>,
    params: ApplyPatchParams,
) -> Result<DocumentPath, CommandError> {
    let (review, replayed, proposed) = review_patch_inner(ctx, &params.path)?;
    if params
        .expected_digest
        .as_ref()
        .is_some_and(|digest| digest != &review.digest)
    {
        return Err(CommandError::Refused(
            "the proposed file changed since review; review it again before applying".into(),
        ));
    }
    if !review.drift.is_empty() {
        return Err(CommandError::Refused(format!(
            "the patch was written against a document that has moved on, so nothing \
         was applied: {}",
            review.drift.join("; ")
        )));
    }
    // The same rule as opening: a patch replaces what is here, and unsaved work is
    // not replaced behind a person's back.
    if ctx.session.is_dirty() && !params.discard {
        return Err(CommandError::Refused(
            "this document has unsaved changes: save it, or apply the patch with \
         discard: true"
                .to_owned(),
        ));
    }
    // Replay into a session of its own and swap it in as one undoable step: a patch
    // that cannot be applied leaves the open document exactly as it was.
    let resolved = crate::session::program::resolve_document(&proposed)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let mut replayed = match replayed {
        Some(session) => session,
        None => crate::session::program::replay(ctx.registry, &resolved.document)
            .map_err(|error| CommandError::Refused(error.to_string()))?,
    };
    replayed.set_recording(true);
    replayed.set_path(Some(params.path.clone()));
    replayed.set_program(resolved.document.program);
    crate::session::program::remember(&params.path);
    let name = proposed.name;
    ctx.session
        .replace_with_patch(replayed, params.path.clone());
    Ok(DocumentPath {
        path: Some(params.path),
        name,
        dirty: ctx.session.is_dirty(),
        records: ctx.session.program().len(),
    })
}

pub(super) fn input_changes(
    before: &Session,
    after: &Session,
) -> impl Iterator<Item = CompareChange> {
    use crate::session::program::inputs;
    cadio_model::diff::input_changes(&inputs(before), &inputs(after))
        .into_iter()
        .map(|c| CompareChange {
            id: c.id,
            command: c.command,
            parameter: c.parameter,
            before: AnyJson(c.before.unwrap_or(Value::Null)),
            after: AnyJson(c.after.unwrap_or(Value::Null)),
        })
}

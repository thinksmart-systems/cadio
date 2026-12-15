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
    /// Digest of the open document at review time.
    base_digest: String,
    /// Digest of the proposed document at review time.
    expected_digest: String,
}

pub(super) fn apply(
    ctx: &mut CallCtx<'_>,
    params: ApplyPatchParams,
) -> Result<DocumentPath, CommandError> {
    let (review, replayed) = review_patch_inner(ctx, &params.path)?;
    if params.expected_digest != review.digest {
        return Err(CommandError::Refused(format!(
            "the proposed file changed since review (including its imported inputs): expected {}, found {}",
            params.expected_digest, review.digest
        )));
    }
    if !review.drift.is_empty() {
        return Err(CommandError::Refused(format!(
            "the patch was written against a document that has moved on, so nothing \
         was applied: {}",
            review.drift.join("; ")
        )));
    }
    let replayed = replayed
        .ok_or_else(|| CommandError::Refused("the proposed document did not replay".into()))?;
    // Bindings and topology selectors can resolve to different saved values on replay.
    // Compare the two editable documents only after checking the original proposal.
    let destination = crate::session::program::save(&replayed);
    if review.base_digest == replayed.review_digest(&destination) {
        return Ok(document_path(ctx.session));
    }
    if params.base_digest != review.base_digest {
        return Err(CommandError::Refused(format!(
            "the open document changed since review: expected {}, found {}",
            params.base_digest, review.base_digest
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
    crate::session::program::remember(&params.path);
    ctx.session.replace_with_patch(replayed, params.path);
    Ok(document_path(ctx.session))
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

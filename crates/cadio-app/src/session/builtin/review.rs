use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CompareParams {
    /// A saved document to compare the open one against.
    #[schemars(extend("format" = "path"))]
    pub path: String,
}

/// One parameter that differs, with both sides as they were written.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareChange {
    pub id: String,
    pub command: String,
    pub parameter: String,
    pub before: AnyJson,
    pub after: AnyJson,
}

/// What changed between a saved version and the open one, by identity.
#[derive(Debug, Serialize, JsonSchema)]
pub struct CompareResult {
    /// Records only the open document has.
    pub added: Vec<String>,
    /// Records only the saved document has.
    pub removed: Vec<String>,
    pub changed: Vec<CompareChange>,
    /// Nothing differs at all.
    pub unchanged: bool,
    /// The geometric half: how much material a changed part gained and lost, where the
    /// kernel can difference the two versions.
    pub volumes: Vec<VolumeChange>,
}

/// Added and removed volume between two versions of one part.
#[derive(Debug, Serialize, JsonSchema)]
pub struct VolumeChange {
    pub id: String,
    /// Material in the open version that the saved one did not have.
    pub added: f64,
    /// Material in the saved version that the open one no longer has.
    pub removed: f64,
    /// The document's unit the two numbers are in.
    pub unit: String,
    /// The grid spacing the two numbers were sampled at, when the boolean could not difference
    /// the pair. Absent when the answer is exact, because an exact answer has no resolution.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolution: Option<f64>,
    /// How far a second, coarser sample put the same change from this one: what the sampled
    /// numbers are worth, so a reviewer reads "66 ± 5" rather than a number a grid happened to give.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uncertainty: Option<f64>,
    /// Why the pair could not be differenced, when it could not: the numbers above are
    /// then zero and mean nothing.
    pub refusal: Option<String>,
}

/// A patch to review or apply: the document text a change would leave behind.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchParams {
    /// The file holding the document the patch proposes.
    #[schemars(extend("format" = "path"))]
    pub path: String,
    /// Apply over unsaved work. A patch that would discard it is refused without this.
    #[serde(default)]
    pub discard: bool,
    /// Optional Git review discussion for this exact pair of documents.
    pub annotations: Option<ReviewAnnotations>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewAnnotations {
    base_digest: String,
    expected_digest: String,
    comments: Vec<ReviewComment>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ReviewComment {
    entity: String,
    parameter: Option<String>,
    text: String,
}

/// One identity-level change a patch makes.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PatchChange {
    /// `added`, `removed` or `changed`.
    pub kind: String,
    /// The record the change is on.
    pub entity: String,
    /// The parameter that changed, when the record is in both versions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parameter: Option<String>,
    /// What the record said before, when it said anything.
    pub before: Option<AnyJson>,
    /// What it says in the patched document.
    pub after: Option<AnyJson>,
    /// Discussion for this exact change, outside the engineering document.
    pub comments: Vec<String>,
}

/// What a patch would change, before anything is applied.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PatchReview {
    /// The text the document would contain.
    pub text: String,
    /// The review identity of that text and the inputs it consumed.
    pub digest: String,
    /// The digest of the open base document when this review was created.
    pub base_digest: String,
    /// The revision of the open base document when this review was created.
    pub base_revision: u64,
    /// The document's unit.
    pub unit: String,
    /// Aggregate volume of the placed product before the patch.
    pub volume_before: Option<f64>,
    /// Aggregate volume of the placed product after the patch.
    pub volume_after: Option<f64>,
    /// Change in aggregate volume (`volume_after - volume_before`).
    pub volume_delta: Option<f64>,
    /// Total faces across placed copies before the patch.
    pub faces_before: usize,
    /// Total faces across placed copies after the patch.
    pub faces_after: usize,
    /// Change in face count (`faces_after - faces_before`).
    pub faces_delta: isize,
    /// Total edges across placed copies before the patch.
    pub edges_before: usize,
    /// Total edges across placed copies after the patch.
    pub edges_after: usize,
    /// Change in edge count (`edges_after - edges_before`).
    pub edges_delta: isize,
    /// The changes, by identity: additions, removals, and the values that differ.
    pub changes: Vec<PatchChange>,
    /// Statements that would resolve to a different entity than the open document's.
    ///
    /// A patch is written against a version, and a version that has moved on is not a set of
    /// numbers to merge: the drift is reported and applying it is refused.
    pub drift: Vec<String>,
}

fn product_metrics(session: &Session) -> Result<(Option<f64>, usize, usize), String> {
    let product = crate::session::mass::ProductMetrics::measure(session)?;
    Ok((product.volume.value(), product.faces, product.edges))
}

/// Compare two sessions by feature identity, refusing cross-unit comparison.
pub(in crate::session) fn compare_sessions(
    before: &Session,
    after: &Session,
    before_label: Option<&str>,
) -> Result<CompareResult, String> {
    // Comparing numbers across units compares nothing: 25 mm and 25 in are the
    // same digits and different parts. Refuse rather than convert silently.
    if before.unit() != after.unit() {
        let subject = before_label.unwrap_or("saved document");
        let target = if before_label.is_some() {
            "the open document"
        } else {
            "resulting document"
        };
        return Err(format!(
            "{subject} is in {} and {target} is in {}: the numbers are not comparable across units",
            before.unit().as_str(),
            after.unit().as_str()
        ));
    }
    let (added, removed, mut changed) = compare_features(before.features(), after.features());
    changed.extend(patch::input_changes(before, after));
    let volumes = volume_changes(before.features(), after.features(), after.unit().as_str());
    Ok(CompareResult {
        unchanged: added.is_empty() && removed.is_empty() && changed.is_empty(),
        added,
        removed,
        changed,
        volumes,
    })
}

/// Replay a proposed document for patch review, turning an identity mismatch into drift text.
pub(in crate::session) fn replay_patch_document(
    registry: &crate::session::Registry,
    proposed: &cadio_model::Document,
    location: ReplayLocation,
) -> Result<(Option<Session>, Vec<String>), crate::session::program::ProgramError> {
    use crate::session::program::{ProgramError, replay_candidate};
    match replay_candidate(registry, proposed, location) {
        Ok(session) => Ok((Some(session), Vec::new())),
        Err((
            row,
            ProgramError::IdentityMismatch {
                record,
                expected,
                actual,
            },
        )) => {
            let scope = row.map_or_else(String::new, |name| format!("configuration {name}: "));
            Ok((
                None,
                vec![format!(
                    "{scope}record {record} resolves to {actual:?} instead of {expected:?}"
                )],
            ))
        }
        Err((Some(name), error)) => Err(ProgramError::Refused {
            record: format!("configuration {name}"),
            message: error.to_string(),
        }),
        Err((None, error)) => Err(error),
    }
}

/// Build a [`PatchReview`] comparing `base_doc` / `base_session` against `proposed`.
pub(in crate::session) fn build_patch_review(
    base_doc: &cadio_model::Document,
    base_session: &Session,
    proposed: &cadio_model::Document,
    after_session: Option<&Session>,
    mut drift: Vec<String>,
) -> Result<PatchReview, String> {
    // The same identity meaning a different kind of statement is the same divergence seen from
    // the other side: the patch was written where that id was something else.
    for record in &proposed.program {
        if let Some(old) = base_doc.program.iter().find(|old| old.id == record.id)
            && old.command != record.command
        {
            drift.push(format!(
                "record {} was `{}` and the patch makes it `{}`",
                record.id, old.command, record.command
            ));
        }
    }
    let diff = cadio_model::diff::diff(base_doc, proposed).map_err(|error| error.to_string())?;
    let mut changes = Vec::new();
    for id in &diff.added {
        changes.push(PatchChange {
            comments: Vec::new(),
            kind: "added".to_owned(),
            entity: id.clone(),
            parameter: None,
            before: None,
            after: proposed
                .program
                .iter()
                .find(|record| record.id == *id)
                .map(|record| AnyJson(serde_json::to_value(&record.params).unwrap_or_default())),
        });
    }
    for id in &diff.removed {
        changes.push(PatchChange {
            comments: Vec::new(),
            kind: "removed".to_owned(),
            entity: id.clone(),
            parameter: None,
            before: base_doc
                .program
                .iter()
                .find(|record| record.id == *id)
                .map(|record| AnyJson(serde_json::to_value(&record.params).unwrap_or_default())),
            after: None,
        });
    }
    for change in &diff.changed {
        changes.push(PatchChange {
            comments: Vec::new(),
            kind: "changed".to_owned(),
            entity: change.id.clone(),
            parameter: Some(change.parameter.clone()),
            before: change.before.clone().map(AnyJson),
            after: change.after.clone().map(AnyJson),
        });
    }
    let (volume_before, faces_before, edges_before) = product_metrics(base_session)?;
    let (volume_after, faces_after, edges_after) = after_session
        .map(product_metrics)
        .transpose()?
        .unwrap_or((None, 0, 0));
    base_session.check_imports(after_session)?;
    Ok(PatchReview {
        text: proposed.to_text(),
        digest: after_session.map_or_else(
            || proposed.digest().to_string(),
            |s| s.review_digest(proposed),
        ),
        base_digest: base_session.review_digest(base_doc),
        base_revision: base_session.revision(),
        unit: base_session.unit().as_str().to_owned(),
        volume_before,
        volume_after,
        volume_delta: volume_after.zip(volume_before).map(|(a, b)| a - b),
        faces_before,
        faces_after,
        faces_delta: faces_after as isize - faces_before as isize,
        edges_before,
        edges_after,
        edges_delta: edges_after as isize - edges_before as isize,
        changes,
        drift,
    })
}

/// What a patch would change: its text, its identity-level change list, and any drift.
///
/// Nothing is applied here. The proposed text is parsed and replayed into a session of its own,
/// so a review says whether it would apply; the open document is untouched either way.
fn review_patch(ctx: &mut CallCtx<'_>, params: PatchParams) -> Result<PatchReview, CommandError> {
    let (mut review, _) = review_patch_inner(ctx, &params.path)?;
    let Some(notes) = params.annotations else {
        return Ok(review);
    };
    if notes.base_digest != review.base_digest || notes.expected_digest != review.digest {
        return Err(CommandError::Refused(
            "the annotated comparison has changed. Review again".into(),
        ));
    }
    for note in notes.comments {
        if note.text.trim().is_empty() {
            return Err(CommandError::InvalidParams(
                "a review comment needs text".into(),
            ));
        }
        let mut matches = review
            .changes
            .iter_mut()
            .filter(|change| change.entity == note.entity && change.parameter == note.parameter);
        let (Some(change), None) = (matches.next(), matches.next()) else {
            return Err(CommandError::Refused(format!(
                "a comment on {} must identify one change by record and parameter",
                note.entity
            )));
        };
        change.comments.push(note.text);
    }
    Ok(review)
}

pub(super) fn review_patch_inner(
    ctx: &CallCtx<'_>,
    path: &str,
) -> Result<(PatchReview, Option<Session>), CommandError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("cannot read {path}: {error}")))?;
    let proposed = cadio_model::Document::parse(&text)
        .map_err(|error| CommandError::Refused(format!("{path}: {error}")))?;
    if proposed.units != ctx.session.unit() {
        return Err(CommandError::Refused(format!(
            "{path} is in {} and the open document is in {}: a patch replaces one document, and \
             the numbers would change meaning",
            proposed.units.as_str(),
            ctx.session.unit().as_str()
        )));
    }
    let (replayed, drift) =
        replay_patch_document(ctx.registry, &proposed, ReplayLocation::file(path))
            .map_err(|other| CommandError::Refused(format!("{path} cannot be applied: {other}")))?;
    let current = crate::session::program::save(ctx.session);
    let review = build_patch_review(&current, ctx.session, &proposed, replayed.as_ref(), drift)
        .map_err(CommandError::Refused)?;
    Ok((review, replayed))
}

fn compare_features(
    before: &[crate::session::Feature],
    after: &[crate::session::Feature],
) -> (Vec<String>, Vec<String>, Vec<CompareChange>) {
    let mut added: Vec<String> = after
        .iter()
        .filter(|new| !before.iter().any(|old| old.id == new.id))
        .map(|new| new.id.clone())
        .collect();
    let mut removed: Vec<String> = before
        .iter()
        .filter(|old| !after.iter().any(|new| new.id == old.id))
        .map(|old| old.id.clone())
        .collect();
    added.sort();
    removed.sort();

    let mut changed = Vec::new();
    let mut shared: Vec<&crate::session::Feature> = before
        .iter()
        .filter(|old| after.iter().any(|new| new.id == old.id))
        .collect();
    shared.sort_by(|left, right| left.id.cmp(&right.id));

    for old in shared {
        let new = after
            .iter()
            .find(|candidate| candidate.id == old.id)
            .expect("shared ids were filtered above");

        let old_command = old.recipe.as_ref().map(|recipe| recipe.command.clone());
        let new_command = new.recipe.as_ref().map(|recipe| recipe.command.clone());
        if old_command != new_command {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "command".to_owned(),
                before: AnyJson(json!(old_command)),
                after: AnyJson(json!(new_command)),
            });
        }

        let old_params = parameters_of(old);
        let new_params = parameters_of(new);
        let mut names: Vec<&String> = old_params.keys().chain(new_params.keys()).collect();
        names.sort();
        names.dedup();
        for name in names {
            let before = old_params.get(name).cloned();
            let after = new_params.get(name).cloned();
            if before != after {
                changed.push(CompareChange {
                    id: new.id.clone(),
                    command: new_command.clone().unwrap_or_default(),
                    parameter: name.clone(),
                    before: AnyJson(before.unwrap_or(Value::Null)),
                    after: AnyJson(after.unwrap_or(Value::Null)),
                });
            }
        }

        if old.suppressed != new.suppressed {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "suppressed".to_owned(),
                before: AnyJson(json!(old.suppressed)),
                after: AnyJson(json!(new.suppressed)),
            });
        }

        // Where a body sits is part of the version even when its recipe is untouched.
        let old_place = json!(old.placement);
        let new_place = json!(new.placement);
        if old_place != new_place {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.clone().unwrap_or_default(),
                parameter: "placement".to_owned(),
                before: AnyJson(old_place),
                after: AnyJson(new_place),
            });
        }

        if old.sketch_constraints != new.sketch_constraints {
            changed.push(CompareChange {
                id: new.id.clone(),
                command: new_command.unwrap_or_default(),
                parameter: "constraints".to_owned(),
                before: AnyJson(json!(old.sketch_constraints)),
                after: AnyJson(json!(new.sketch_constraints)),
            });
        }
    }

    (added, removed, changed)
}

/// A feature's recipe parameters as named values; a recipe whose parameters are not an
/// object contributes one value called `params`.
fn parameters_of(feature: &crate::session::Feature) -> std::collections::BTreeMap<String, Value> {
    let mut named = std::collections::BTreeMap::new();
    let Some(recipe) = feature.recipe.as_ref() else {
        return named;
    };
    match recipe.params.as_object() {
        Some(object) => {
            for (key, value) in object {
                named.insert(key.clone(), value.clone());
            }
        }
        None => {
            named.insert("params".to_owned(), recipe.params.clone());
        }
    }
    named
}

/// The geometric half of a version comparison: what material the open version has that the
/// saved one did not, and the other way round.
///
/// A prism whose outline is straight segments is differenced exactly, by differencing the outlines
/// and multiplying by the sweep. Any other pair is sampled, and the sample states the grid it came
/// from and the error a second grid put on it. A pair no grid can tell apart — a change finer than
/// a cell, or one that moves too far between two grids — is refused in words, because a zero that
/// means "I do not know" is the one number a reviewer must never be given.
fn volume_changes(
    before: &[crate::session::Feature],
    after: &[crate::session::Feature],
    unit: &str,
) -> Vec<VolumeChange> {
    let mut shared: Vec<&crate::session::Feature> = before
        .iter()
        .filter(|old| after.iter().any(|new| new.id == old.id))
        .collect();
    shared.sort_by(|left, right| left.id.cmp(&right.id));

    let mut changes = Vec::new();
    for old in shared {
        let new = after
            .iter()
            .find(|candidate| candidate.id == old.id)
            .expect("shared ids were filtered above");
        if old.recipe == new.recipe && old.suppressed == new.suppressed {
            continue;
        }
        let (added, removed, resolution, uncertainty, refusal) = match differenced(old, new) {
            Ok((added, removed, resolution, uncertainty)) => {
                (added, removed, resolution, uncertainty, None)
            }
            Err(reason) => (0.0, 0.0, None, None, Some(reason)),
        };
        changes.push(VolumeChange {
            id: new.id.clone(),
            added,
            removed,
            unit: unit.to_owned(),
            resolution,
            uncertainty,
            refusal,
        });
    }
    changes
}

/// Added and removed volume between two versions of one part, or the words that say why the
/// kernel cannot answer.
fn differenced(
    before: &crate::session::Feature,
    after: &crate::session::Feature,
) -> Result<(f64, f64, Option<f64>, Option<f64>), String> {
    // The outline boolean is exact where it applies; a pair it cannot difference — two bodies that
    // share a face or an edge, a body that is not a prism — is sampled, and the answer states the
    // grid it came from.
    let refusal = match outline_difference(before, after) {
        Ok((added, removed)) => return Ok((added, removed, None, None)),
        Err(reason) => reason,
    };
    let (Some(old_body), Some(new_body)) = (before.body.as_ref(), after.body.as_ref()) else {
        return Err(refusal);
    };
    let change = cadio_kernel::compare::difference_volumes(
        old_body,
        new_body,
        cadio_model::Tolerance::default(),
    )
    .map_err(|error| format!("{refusal}; and the sample cannot answer either: {error}"))?;
    Ok((
        change.added,
        change.removed,
        Some(change.resolution),
        Some(change.uncertainty),
    ))
}

fn outline_difference(
    before: &crate::session::Feature,
    after: &crate::session::Feature,
) -> Result<(f64, f64), String> {
    let old_body = before
        .body
        .as_ref()
        .ok_or_else(|| format!("`{}` has no body in the saved version", before.id))?;
    let new_body = after
        .body
        .as_ref()
        .ok_or_else(|| format!("`{}` has no body in the open version", after.id))?;

    let (old_sweep, new_sweep) = match (old_body.sweep, new_body.sweep) {
        (Some(old), Some(new)) => (old, new),
        _ => {
            return Err(format!(
                "`{}` is not a profile swept into a prism in both versions, so the kernel \
                 cannot difference them",
                after.id
            ));
        }
    };
    let same = |a: f64, b: f64| (a - b).abs() <= 1e-9;
    let same_place = same(old_sweep.plane.origin.x, new_sweep.plane.origin.x)
        && same(old_sweep.plane.origin.y, new_sweep.plane.origin.y)
        && same(old_sweep.plane.origin.z, new_sweep.plane.origin.z)
        && same(old_sweep.plane.normal.x, new_sweep.plane.normal.x)
        && same(old_sweep.plane.normal.y, new_sweep.plane.normal.y)
        && same(old_sweep.plane.normal.z, new_sweep.plane.normal.z);
    if !same_place
        || !same(old_sweep.below, new_sweep.below)
        || !same(old_sweep.above, new_sweep.above)
    {
        return Err(format!(
            "`{}` was swept on a different plane or by a different depth in each version, so \
             its outlines are not comparable",
            after.id
        ));
    }

    let old_profile = outline_for_volume(before)?;
    let new_profile = outline_for_volume(after)?;
    let height = old_sweep.below + old_sweep.above;
    let tolerance = cadio_model::Tolerance::for_scale(height.max(1.0));

    // What both versions have in common is the overlap; what one has beyond it is what was
    // gained or lost. A pair that does not overlap at all is not an error: nothing is common.
    let common = common_area(&old_profile, &new_profile, tolerance)
        .map_err(|error| format!("`{}`: {error}", after.id))?;
    let old_area = old_profile.area();
    let new_area = new_profile.area();
    Ok(((new_area - common) * height, (old_area - common) * height))
}

/// The area both outlines enclose. An intersection that leaves no region is zero, not a
/// failure: the identity `added = B - A∩B`, `removed = A - A∩B` needs that zero.
fn common_area(
    a: &cadio_model::Profile,
    b: &cadio_model::Profile,
    tolerance: cadio_model::Tolerance,
) -> Result<f64, String> {
    match cadio_kernel::intersect_profiles(a, b, tolerance) {
        Ok(profile) => Ok(profile.area()),
        Err(cadio_kernel::KernelError::Unsupported { reason, .. })
            if reason.starts_with("the operation leaves no region") =>
        {
            Ok(0.0)
        }
        Err(error) => Err(format!("{error}")),
    }
}

/// The outline a recipe was swept from, for the commands whose outline is straight segments.
fn outline_for_volume(feature: &crate::session::Feature) -> Result<cadio_model::Profile, String> {
    let recipe = feature
        .recipe
        .as_ref()
        .ok_or_else(|| format!("`{}` has no recipe to read", feature.id))?;
    let value = |key: &str| -> f64 {
        recipe
            .params
            .get(key)
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(0.0)
    };
    match recipe.command.as_str() {
        cadio_model::commands::CREATE_BODY => Ok(cadio_model::Profile::rectangle(
            value("width"),
            value("height"),
        )),
        "doc.create_slot" => Err(format!(
            "`{}` is a slot, whose outline has arcs, and a boolean of outlines refuses arcs",
            feature.id
        )),
        cadio_model::commands::CREATE_PROFILE => {
            crate::session::Session::profile_from_recipe(recipe)
                .map_err(|error| format!("`{}`: {error}", feature.id))
        }
        other => Err(format!(
            "`{}` was built by `{other}`, whose body is not a prism of straight segments, so \
             the kernel cannot difference its two versions",
            feature.id
        )),
    }
}

pub(super) fn proposals(commands: &mut Vec<Command>) {
    commands.extend([
        command::<PatchParams, PatchReview>(
            "doc.patch",
            "Review what a document would change, without changing anything",
            "Review patch",
            Group::Document,
            None,
            review_patch,
        )
        .off_tile(),
        command::<patch::ApplyPatchParams, DocumentPath>(
            "doc.apply_patch",
            "Apply a reviewed document patch in one step",
            "Apply patch",
            Group::Document,
            None,
            patch::apply,
        )
        .off_tile(),
        command::<CompareParams, CompareResult>(
            "doc.compare",
            "Compare the open document with a saved version",
            "Compare",
            Group::Observe,
            None,
            |ctx, params| {
                // Compare what the two documents *mean*, not how they were written: a
                // parameter change appends a record, so a record diff would report an
                // addition where a person wants to read one changed number.
                let text = std::fs::read_to_string(&params.path).map_err(|error| {
                    CommandError::Refused(format!("cannot read {}: {error}", params.path))
                })?;
                let saved = cadio_model::Document::parse(&text)
                    .map_err(|error| CommandError::Refused(format!("{}: {error}", params.path)))?;
                let saved_session =
                    replay_editable(ctx.registry, &saved, ReplayLocation::file(&params.path))
                        .map_err(|error| {
                            CommandError::Refused(format!("{}: {error}", params.path))
                        })?;
                compare_sessions(&saved_session, ctx.session, Some(&params.path))
                    .map_err(CommandError::Refused)
            },
        )
        .off_tile(),
    ]);
}

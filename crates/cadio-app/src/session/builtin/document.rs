use super::*;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PathParams {
    /// Where the document is. Absent means the most recently opened one, which is
    /// what the open key asks for when a person has not named a file yet.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
    /// Replace unsaved changes instead of refusing.
    #[serde(default)]
    pub discard: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RecoverParams {
    /// Where the recovery file is. Absent means the installation's own.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NewParams {
    /// Throw away unsaved changes instead of refusing.
    #[serde(default)]
    pub discard: bool,
    /// The unit the new document is written in: `mm`, `cm`, `m` or `in`. Absent keeps
    /// the default, and an unknown name is refused rather than guessed.
    #[serde(default)]
    pub unit: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveParams {
    /// Where to write. Absent means the document's own path, or a default place
    /// under the user's data directory for a document that has never been saved.
    #[serde(default)]
    #[schemars(extend("format" = "path"))]
    pub path: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetParams {
    /// The feature to change.
    pub id: String,
    /// Parameters to merge, in the command's own vocabulary.
    pub params: AnyJson,
    /// Optional complete constraint replacement for an edited profile.
    #[serde(default)]
    pub constraints: Option<Vec<crate::session::sketch_constraints::SketchConstraint>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetConstraintsParams {
    /// Target `doc.create_profile` feature ID.
    pub id: String,
    /// Complete replacement list of 2D sketch constraints (`[]` clears stored constraints).
    pub constraints: Vec<crate::session::sketch_constraints::SketchConstraint>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RecentInfo {
    /// Most recently opened first, with when each was opened.
    pub entries: Vec<crate::session::program::Recent>,
    /// Where unsaved work is kept, whether or not it exists.
    pub autosave: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DiscardInfo {
    /// Whether there was unsaved work to throw away.
    pub discarded: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FeatureIdParams {
    /// Target feature ID.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OptionalFeatureIdParams {
    /// Target feature ID; absent uses the active single-body selection.
    #[serde(default)]
    pub id: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentPath {
    pub path: Option<String>,
    pub name: String,
    pub dirty: bool,
    pub records: usize,
}

pub(super) fn document_path(session: &Session) -> DocumentPath {
    DocumentPath {
        path: session.path().map(str::to_owned),
        name: session.name().to_owned(),
        dirty: session.is_dirty(),
        records: session.program().len(),
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildAsyncParams {
    /// Optional Document Program text to validate and rebuild off-thread; when omitted,
    /// rebuilds the active session's saved program.
    #[serde(default)]
    pub text: Option<String>,
    /// Optional deterministic per-run delay budget in milliseconds (capped at `5000 ms`).
    #[serde(default)]
    pub delay_ms: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildAsyncInfo {
    pub accepted: bool,
    pub generation: u64,
    pub total: usize,
    pub delay_ms: u64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RebuildCancelInfo {
    pub cancelled: bool,
    pub generation: Option<u64>,
}

/// A committed feature's editable numbers. The id says which one; everything
/// else is a value its own command validates.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetFeatureParams {
    /// The feature to change.
    pub id: String,
    /// Edge length in world units, inside the range the session accepts.
    #[schemars(title = "Size", range(min = 0.05, max = 20.0))]
    pub size: f32,
}

/// The rollback bar, named by how many features stay in the model.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RollbackParams {
    /// Features to keep, from the front. `0` empties the model; the document's
    /// own feature count shows the whole thing again.
    #[schemars(range(min = 0))]
    pub index: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RollbackResult {
    pub changed: bool,
    pub rollback: usize,
    pub features: usize,
    pub revision: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HistoryResult {
    pub changed: bool,
    pub revision: u64,
    pub undo_depth: usize,
    pub redo_depth: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SuppressParams {
    /// The feature to suppress or bring back.
    pub id: String,
    /// `true` takes it out of the model, `false` puts it back.
    pub suppressed: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HiddenParams {
    /// The feature to hide or show.
    pub id: String,
    /// `true` hides it from the viewport while keeping it in the model, `false` shows it again.
    pub hidden: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenameParams {
    /// The feature to rename.
    #[schemars(title = "Feature")]
    pub id: String,
    /// The new name shown in the tree.
    #[schemars(title = "Name")]
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteParams {
    /// The feature to remove.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeleteManyParams {
    /// The features to remove, as one edit.
    pub ids: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeleteManyResult {
    /// The identities that are gone, in the order they were removed.
    pub deleted: Vec<String>,
    /// How many features the document still holds.
    pub remaining: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DeleteResult {
    /// The identity that is gone.
    pub deleted: String,
    /// How many features the document still holds.
    pub remaining: usize,
}

fn parse_document_text(text: &str) -> Result<cadio_model::Document, CommandError> {
    if text.trim().is_empty() {
        return Err(CommandError::Refused(
            "the text is empty: there is no document to read".to_owned(),
        ));
    }
    cadio_model::Document::parse(text)
        .map_err(|error| CommandError::InvalidParams(error.to_string()))
}

/// Parse optional Document Program text (or clone the active session's saved program) and verify
/// all commands exist in `registry` before submitting an off-thread rebuild.
pub fn prepare_rebuild_document(
    registry: &crate::session::Registry,
    session: &Session,
    text: Option<&str>,
) -> Result<cadio_model::Document, CommandError> {
    let document = match text {
        Some(raw) => parse_document_text(raw)?,
        None => crate::session::program::save(session),
    };
    crate::session::program::validate(registry, &document)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    Ok(document)
}

/// Read a document written as records into the document, and say what it holds.
///
/// The text is the same form `doc.save` writes, so reading is replaying: a document that opens is
/// a document that was written, and no second surface stands between the two.
fn read_records(
    registry: &crate::session::Registry,
    session: &mut Session,
    text: &str,
) -> Result<RunResult, CommandError> {
    let document = parse_document_text(text)?;
    let ran = document.program.len();
    let replayed = replay_editable(registry, &document, ReplayLocation::of(session))
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    session.replace_with(replayed);
    Ok(RunResult {
        ran,
        features: session
            .features()
            .iter()
            .map(|feature| FeatureInfo::of_in(session, feature))
            .collect(),
    })
}

pub(super) fn recovery(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, RecentInfo>(
            "doc.recent",
            "List recently opened documents",
            "Recent",
            Group::Document,
            None,
            |_ctx, _| {
                Ok(RecentInfo {
                    entries: crate::session::program::recent(),
                    autosave: Some(crate::session::program::autosave_path()),
                })
            },
        )
        .off_tile(),
        command::<RecoverParams, DocumentPath>(
            "doc.recover",
            "Recover unsaved work",
            "Recover",
            Group::Document,
            Some("ctrl-shift-r"),
            |ctx, params: RecoverParams| {
                let path = params
                    .path
                    .clone()
                    .unwrap_or_else(crate::session::program::autosave_path);
                let text = std::fs::read_to_string(&path).map_err(|error| {
                    CommandError::Refused(format!("no recovery file at {path}: {error}"))
                })?;
                let document = cadio_model::Document::parse(&text)
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                let replayed =
                    replay_editable(ctx.registry, &document, ReplayLocation::file(&path))
                        .map_err(|error| CommandError::Refused(error.to_string()))?;
                let name = document.name.clone();
                *ctx.session = replayed;
                Ok(DocumentPath {
                    path: Some(path),
                    name,
                    dirty: true,
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
        command::<TextParams, RunResult>(
            "doc.load_text",
            "Read a document written as records and replay it",
            "Read records",
            Group::Document,
            Some("ctrl-enter"),
            |ctx, params| {
                // The pane's content is interface state, which the snapshot carries: a call that
                // names no text reads exactly what is on screen.
                let text = params.text.unwrap_or_else(|| ctx.ui.text_source.clone());
                read_records(ctx.registry, ctx.session, &text)
            },
        )
        .off_tile(),
        command::<ApplyRustDslParams, ApplyRustDslInfo>(
            "doc.apply_rust_dsl",
            "Evaluate cadio-design Rust DSL source in-process and replay it atomically",
            "Apply Rust DSL",
            Group::Document,
            None,
            |ctx, params| apply_rust_dsl_source(ctx.registry, ctx.session, &params.source),
        )
        .off_tile(),
    ]);
}

pub(super) fn rebuild(commands: &mut Vec<Command>) {
    commands.extend([
        command::<RebuildAsyncParams, RebuildAsyncInfo>(
            "ui.rebuild_async",
            "Validate and schedule an asynchronous background document rebuild",
            "Async rebuild",
            Group::System,
            None,
            |ctx, params| {
                let document =
                    prepare_rebuild_document(ctx.registry, ctx.session, params.text.as_deref())?;
                let delay_ms = params
                    .delay_ms
                    .unwrap_or(0)
                    .min(crate::session::rebuild::MAX_REBUILD_DELAY_MS);
                Ok(RebuildAsyncInfo {
                    accepted: true,
                    generation: 0,
                    total: document.program.len(),
                    delay_ms,
                })
            },
        )
        .off_tile(),
        command::<NoParams, RebuildCancelInfo>(
            "ui.rebuild_cancel",
            "Cancel an active background document rebuild without mutating the document",
            "Stop rebuild",
            Group::System,
            None,
            |_, _| {
                Ok(RebuildCancelInfo {
                    cancelled: false,
                    generation: None,
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn files(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, DiscardInfo>(
            "doc.discard_recovery",
            "Throw away unsaved work",
            "Discard",
            Group::Document,
            None,
            |_, _| {
                let path = crate::session::program::autosave_path();
                let discarded = std::fs::remove_file(&path).is_ok();
                Ok(DiscardInfo { discarded })
            },
        )
        .off_tile(),
        command::<NewParams, DocumentPath>(
            "doc.new",
            "New document",
            "New",
            Group::Document,
            None,
            |ctx, params: NewParams| {
                // A person who has unsaved work should not lose it by pressing the
                // key that starts a document. Either they save it, or they say so.
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(
                        "this document has unsaved changes: save it, or start a new one with \
                         discard: true"
                            .to_owned(),
                    ));
                }
                let unit = match params.unit.as_deref() {
                    None => cadio_model::Unit::Millimetre,
                    Some(name) => cadio_model::Unit::parse(name).ok_or_else(|| {
                        CommandError::Refused(format!(
                            "`{name}` is not a unit; write mm, cm, m or in"
                        ))
                    })?,
                };
                ctx.session.new_document_in(unit);
                ctx.session.view_mut().reset_inspection();
                Ok(document_path(ctx.session))
            },
        )
        .off_tile(),
        command::<SaveParams, DocumentPath>(
            "doc.save",
            "Save the document",
            "Save",
            Group::Document,
            Some("ctrl-s"),
            |ctx, params| {
                let path =
                    crate::session::program::save_destination(ctx.session, params.path.as_deref());
                let is_rust_path = std::path::Path::new(&path)
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
                let contents = if is_rust_path {
                    let document = crate::session::program::save(ctx.session);
                    if document.units != cadio_model::Unit::Millimetre {
                        return Err(CommandError::Refused(format!(
                            "cannot save {path} as standalone Rust DSL without losing document units ({}); save as .cadio instead",
                            document.units.as_str(),
                        )));
                    }
                    if !document.configurations.is_empty()
                        || document.active_configuration.is_some()
                    {
                        return Err(CommandError::Refused(format!(
                            "cannot save {path} as Rust DSL without losing named configurations; save as .cadio instead"
                        )));
                    }
                    if !document.custom_features.is_empty() {
                        return Err(CommandError::Refused(format!(
                            "cannot save {path} as Rust DSL without losing custom feature metadata/suppression; save as .cadio instead"
                        )));
                    }
                    if !document.links.is_empty() {
                        return Err(CommandError::Refused(format!(
                            "cannot save {path} as Rust DSL without losing external document links; save as .cadio instead"
                        )));
                    }
                    if let Some(authored) = ctx.session.authored_rust_source() {
                        let eval_materials = cadio_design::eval_rust_dsl(authored)
                            .ok()
                            .map(|evaluated| evaluated.document.entity_materials);
                        if eval_materials.as_ref() != Some(&document.entity_materials) {
                            return Err(CommandError::Refused(format!(
                                "cannot save {path} as Rust DSL without losing material edits made outside the Rust source; edit `.material(...)` in the Code pane or save as .cadio instead"
                            )));
                        }
                        authored.to_owned()
                    } else {
                        let lifted = cadio_design::lift_document(&document);
                        if !lifted.is_complete() {
                            let sample = lifted
                                .unlifted
                                .iter()
                                .take(3)
                                .map(|u| format!("{} ({})", u.record_id, u.command))
                                .collect::<Vec<_>>()
                                .join(", ");
                            return Err(CommandError::Refused(format!(
                                "cannot save {path} as Rust DSL without losing {} unsupported record(s) [{sample}]; save as .cadio instead",
                                lifted.unlifted.len(),
                            )));
                        }
                        lifted.source
                    }
                } else {
                    crate::session::program::save(ctx.session).to_text()
                };
                if let Some(parent) = std::path::Path::new(&path).parent() {
                    std::fs::create_dir_all(parent).map_err(|error| {
                        CommandError::Refused(format!(
                            "cannot create {}: {error}",
                            parent.display()
                        ))
                    })?;
                }
                std::fs::write(&path, contents).map_err(|error| {
                    CommandError::Refused(format!("cannot write {path}: {error}"))
                })?;
                ctx.session.mark_saved(path.clone());
                crate::session::program::remember(&path);
                Ok(document_path(ctx.session))
            },
        ),
        command::<PathParams, DocumentPath>(
            "doc.open",
            "Open the last document, or the one named",
            "Reopen",
            Group::Document,
            None,
            |ctx, params| {
                let path = match params.path {
                    Some(path) => path,
                    None => crate::session::program::recent_paths()
                        .into_iter()
                        .next()
                        .ok_or_else(|| {
                            CommandError::Refused(
                                "no path was given and no document has been opened yet".to_owned(),
                            )
                        })?,
                };
                // The same rule as starting a new document: an open replaces what
                // is here, so it does not do it behind a person's back.
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(format!(
                        "this document has unsaved changes: save it, or open {path} with \
                         discard: true"
                    )));
                }
                let (replayed, name) = open_replayed_session(ctx.registry, &path)?;
                *ctx.session = replayed;
                Ok(DocumentPath {
                    path: Some(path),
                    name,
                    dirty: false,
                    records: ctx.session.program().len(),
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn history(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SuppressParams, FeatureInfo>(
            "doc.set_suppressed",
            "Suppress a feature, or bring it back",
            "Suppress",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_suppressed(&params.id, params.suppressed)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id"),
        command::<HiddenParams, FeatureInfo>(
            "doc.set_hidden",
            "Hide a feature from the viewport, or show it",
            "Visibility",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .set_feature_hidden(&params.id, params.hidden)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<RenameParams, FeatureInfo>(
            "doc.rename_feature",
            "Rename a feature",
            "Rename",
            Group::Modify,
            None,
            |ctx, params| {
                let feature = ctx
                    .session
                    .rename_feature(&params.id, &params.name)
                    .map_err(CommandError::Refused)?;
                Ok(FeatureInfo::of(&feature))
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<DeleteManyParams, DeleteManyResult>(
            "doc.delete_features",
            "Remove the selected features",
            "Delete",
            Group::Modify,
            Some("shift-delete"),
            |ctx, params| {
                let deleted = ctx
                    .session
                    .delete_features(&params.ids)
                    .map_err(CommandError::Refused)?;
                Ok(DeleteManyResult {
                    deleted,
                    remaining: ctx.session.features().len(),
                })
            },
        )
        .recorded()
        .on_selection("ids")
        .accepts_many(),
        command::<DeleteParams, DeleteResult>(
            "doc.delete_feature",
            "Remove a feature",
            "Delete",
            Group::Modify,
            None,
            |ctx, params| {
                let deleted = ctx
                    .session
                    .delete_feature(&params.id)
                    .map_err(CommandError::Refused)?;
                Ok(DeleteResult {
                    deleted,
                    remaining: ctx.session.features().len(),
                })
            },
        )
        .recorded()
        .on_selection("id")
        .off_tile(),
        command::<NoParams, HistoryResult>(
            "doc.undo",
            "Undo the document",
            "Undo",
            Group::Document,
            None,
            |ctx, _| {
                let changed = ctx.session.undo();
                Ok(HistoryResult {
                    changed,
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                })
            },
        )
        .requiring(Requirement::Undo),
        command::<RollbackParams, RollbackResult>(
            "doc.rollback",
            "Roll the model back",
            "Rollback",
            Group::Document,
            None,
            |ctx, params| {
                if params.index > ctx.session.features().len() {
                    return Err(CommandError::InvalidParams(format!(
                        "index {} is past the {} features the document holds",
                        params.index,
                        ctx.session.features().len()
                    )));
                }
                let changed = ctx.session.set_rollback(params.index);
                Ok(RollbackResult {
                    changed,
                    rollback: ctx.session.rollback(),
                    features: ctx.session.features().len(),
                    revision: ctx.session.revision(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, HistoryResult>(
            "doc.redo",
            "Redo",
            "Redo",
            Group::Document,
            Some("ctrl-shift-z"),
            |ctx, _| {
                let changed = ctx.session.redo();
                Ok(HistoryResult {
                    changed,
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                })
            },
        )
        .requiring(Requirement::Redo),
    ]);
}

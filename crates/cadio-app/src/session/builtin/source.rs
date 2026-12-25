use super::*;

/// Parameters for `ui.source_hover`: preselect entities owned by a 1-based source line, or clear.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceHoverParams {
    /// 1-based source line number to preselect; absent clears source hover preselection.
    #[serde(default)]
    pub line: Option<usize>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceHoverInfo {
    pub line: Option<usize>,
    pub entities: Vec<String>,
}

/// Which representation the desktop `Source` pane (`text:pane`) or unified right dock displays.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SourceMode {
    #[default]
    Program,
    Rust,
    Inspector,
}

/// Parameters for `ui.source_mode`: switch the unified dock or `Source` pane between `.cadio` program, `Rust DSL`, and `Inspector`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceModeParams {
    pub mode: SourceMode,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceModeInfo {
    pub mode: SourceMode,
    pub open: bool,
}

/// Parameters for `ui.right_dock_split`: split or merge the Source pane beside the Inspector dock.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RightDockSplitParams {
    /// Explicit split mode; absent flips the current split state.
    #[serde(default)]
    pub split: Option<bool>,
}

/// Reported split state for the right inspector dock.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RightDockSplitInfo {
    pub split: bool,
}

/// Parameters for `ui.metrics_toggle`: collapse or expand the Inspector Metrics summary strip.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricsToggleParams {
    /// Explicit collapsed state; absent flips the current state.
    #[serde(default)]
    pub collapsed: Option<bool>,
}

/// Reported collapsed state for the Inspector Metrics strip.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MetricsToggleInfo {
    pub collapsed: bool,
}

/// Parameters for `ui.provenance_toggle`: collapse or expand the Inspector Provenance section.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceToggleParams {
    /// Explicit collapsed state; absent flips the current state.
    #[serde(default)]
    pub collapsed: Option<bool>,
}

/// Reported collapsed state for the Inspector Provenance section.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceToggleInfo {
    pub collapsed: bool,
}

/// One record that lacked a typed `cadio-design` builder when lifting a document to Rust DSL.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct UnliftedInfo {
    pub record_id: String,
    pub command: String,
    pub reason: String,
}

/// Result of `observe.rust_dsl`: active project Rust source or live lifted `cadio-design` DSL.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustDslInfo {
    pub source: String,
    pub complete: bool,
    pub project_backed: bool,
    pub part_entries: Vec<String>,
    pub assembly_entries: Vec<String>,
    pub unlifted: Vec<UnliftedInfo>,
}

/// Parameters for `doc.apply_rust_dsl`: evaluate Rust DSL source in-process and replay atomically.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyRustDslParams {
    /// Base Rust DSL program. The document keeps its configuration table and selected row.
    pub source: String,
}

/// Result of `doc.apply_rust_dsl`: record/parameter/ownership counts and resulting features.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyRustDslInfo {
    pub records: usize,
    pub parameters: usize,
    pub bindings: usize,
    pub ownership_entries: usize,
    pub revision: u64,
    pub features: Vec<FeatureInfo>,
}

/// One parameter's Strict AST Ownership entry in the active authored Rust DSL buffer.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstOwnershipEntryInfo {
    pub record_index: usize,
    pub record_id: String,
    pub json_key: String,
    /// `"direct_literal"`, `"single_var"`, `"formula_locked"`, or `"loop_locked"`.
    pub kind: String,
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub expr: String,
    pub value: f64,
    pub editable: bool,
}

/// Result of `observe.ast_ownership`: Strict AST Ownership entries for the active document.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AstOwnershipInfo {
    pub active: bool,
    pub entries: Vec<AstOwnershipEntryInfo>,
}

/// Parameters for `ui.rust_edit`: toggle or set inline Rust DSL editor mode and optional buffer text.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustEditParams {
    #[serde(default)]
    pub active: Option<bool>,
    #[serde(default)]
    pub text: Option<String>,
}

/// State of inline Rust DSL edit mode reported by `ui.rust_edit`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RustEditInfo {
    pub editing: bool,
}

/// Parameters for `ui.jump_source_line`: switch to Rust DSL view and highlight a 1-based line.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JumpSourceLineParams {
    pub line: usize,
}

/// Result of `ui.jump_source_line`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct JumpSourceLineInfo {
    pub line: usize,
    pub open: bool,
}

/// Parameters for `ui.source_scrub`: live non-mutating source numeric literal scrub or commit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubParams {
    /// 1-based source line containing the numeric literal.
    #[serde(default)]
    pub line: Option<usize>,
    /// 0-based numeric literal index within that line's parameter JSON.
    #[serde(default)]
    pub nth: Option<usize>,
    /// Candidate numeric value to preview or commit.
    #[serde(default)]
    pub value: Option<f64>,
    /// Commit the scrubbed edit in one undoable step (`false` previews non-mutatingly).
    #[serde(default)]
    pub commit: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubInfo {
    pub active: bool,
    pub line: Option<usize>,
    pub nth: Option<usize>,
    pub value: Option<f64>,
    pub committed: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceScrubCancelInfo {
    pub cancelled: bool,
}

/// Evaluate `cadio-design` Rust DSL source in-process and replay onto `session` as 1 undo step.
/// On any parse, evaluation, binding, or kernel error, leaves `session` completely untouched.
pub(super) fn apply_rust_dsl_source(
    registry: &crate::session::Registry,
    session: &mut Session,
    source: &str,
) -> Result<ApplyRustDslInfo, CommandError> {
    let (document, ownership, declared_params) =
        crate::session::program::rust_edit(session, source).map_err(CommandError::Refused)?;
    let records = document.program.len();
    let parameters = document.parameters.len();
    let bindings = document.bindings.len();
    let ownership_entries = ownership.len();
    let mut replayed = replay_editable(registry, &document, ReplayLocation::of(session))
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    replayed.set_rust_dsl_state(Some(source.to_owned()), Some(ownership), declared_params);
    session.replace_with(replayed);
    Ok(ApplyRustDslInfo {
        records,
        parameters,
        bindings,
        ownership_entries,
        revision: session.revision(),
        features: session
            .features()
            .iter()
            .map(|feature| FeatureInfo::of_in(session, feature))
            .collect(),
    })
}

pub(super) fn panels(commands: &mut Vec<Command>) {
    commands.extend([
        command::<SourceHoverParams, SourceHoverInfo>(
            "ui.source_hover",
            "Preselect viewport body(ies) owned by a source line without mutating selection or history",
            "Source hover",
            Group::System,
            None,
            |_, params| {
                if params.line == Some(0) {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1 when specified".to_owned(),
                    ));
                }
                Ok(SourceHoverInfo {
                    line: params.line,
                    entities: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<SourceModeParams, SourceModeInfo>(
            "ui.source_mode",
            "Switch unified dock or Source pane between Document Program, live Rust DSL, and Inspector",
            "Source mode",
            Group::System,
            None,
            |_, params| {
                Ok(SourceModeInfo {
                    mode: params.mode,
                    open: params.mode != SourceMode::Inspector,
                })
            },
        )
        .off_tile(),
        command::<RightDockSplitParams, RightDockSplitInfo>(
            "ui.right_dock_split",
            "Split or merge the Source pane beside the Inspector dock",
            "Split dock",
            Group::System,
            None,
            |_, params| {
                Ok(RightDockSplitInfo {
                    split: params.split.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<MetricsToggleParams, MetricsToggleInfo>(
            "ui.metrics_toggle",
            "Collapse or expand the Inspector Metrics summary strip",
            "Metrics toggle",
            Group::System,
            None,
            |_, params| {
                Ok(MetricsToggleInfo {
                    collapsed: params.collapsed.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<ProvenanceToggleParams, ProvenanceToggleInfo>(
            "ui.provenance_toggle",
            "Collapse or expand the Inspector Provenance diagnostics section",
            "Provenance toggle",
            Group::System,
            None,
            |_, params| {
                Ok(ProvenanceToggleInfo {
                    collapsed: params.collapsed.unwrap_or(true),
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn editing(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, RustDslInfo>(
            "observe.rust_dsl",
            "Read or lift the active document as typed cadio-design Rust DSL",
            "Inspect Rust DSL",
            Group::Observe,
            None,
            |ctx, _| {
                if let Some(project) = ctx.session.design() {
                    let lib_path = project.dir.join("src/lib.rs");
                    let source = std::fs::read_to_string(&lib_path).map_err(|error| {
                        CommandError::Refused(format!("{}: {error}", lib_path.display()))
                    })?;
                    return Ok(RustDslInfo {
                        source,
                        complete: true,
                        project_backed: true,
                        part_entries: project.parts(),
                        assembly_entries: Vec::new(),
                        unlifted: Vec::new(),
                    });
                }
                if let Some(authored) = ctx.session.authored_rust_source() {
                    let (part_entries, assembly_entries) =
                        match cadio_design::eval_rust_dsl(authored) {
                            Ok(evaluated) => (
                                evaluated
                                    .parts
                                    .iter()
                                    .map(|part| part.name().to_owned())
                                    .collect(),
                                evaluated
                                    .assemblies
                                    .iter()
                                    .map(|asm| asm.name().to_owned())
                                    .collect(),
                            ),
                            Err(_) => (Vec::new(), Vec::new()),
                        };
                    return Ok(RustDslInfo {
                        source: authored.to_owned(),
                        complete: true,
                        project_backed: false,
                        part_entries,
                        assembly_entries,
                        unlifted: Vec::new(),
                    });
                }
                let document = crate::session::program::save(ctx.session);
                let lifted = cadio_design::lift_document(&document);
                let complete = lifted.is_complete();
                Ok(RustDslInfo {
                    source: lifted.source,
                    complete,
                    project_backed: false,
                    part_entries: lifted.part_entries,
                    assembly_entries: lifted.assembly_entries,
                    unlifted: lifted
                        .unlifted
                        .into_iter()
                        .map(|item| UnliftedInfo {
                            record_id: item.record_id,
                            command: item.command,
                            reason: item.reason,
                        })
                        .collect(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, AstOwnershipInfo>(
            "observe.ast_ownership",
            "Read Strict AST Ownership classifications for the active authored Rust DSL buffer",
            "Inspect AST ownership",
            Group::Observe,
            None,
            |ctx, _| {
                let Some(bindings) = ctx.session.ast_bindings() else {
                    return Ok(AstOwnershipInfo {
                        active: false,
                        entries: Vec::new(),
                    });
                };
                let authored = ctx.session.authored_rust_source().unwrap_or_default();
                let program = ctx.session.program();
                let entries = bindings
                    .iter()
                    .map(|((record_index, json_key), ownership)| {
                        let record_id = program
                            .get(record_index)
                            .map(|record| record.id.clone())
                            .unwrap_or_default();
                        let (kind, line, name, expr) = match ownership {
                            cadio_design::AstOwnership::DirectLiteral {
                                line,
                                byte_start,
                                byte_end,
                                value,
                            } => {
                                let slice = authored
                                    .get(*byte_start..*byte_end)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("{value}"));
                                ("direct_literal".to_owned(), *line, None, slice)
                            }
                            cadio_design::AstOwnership::SingleVar {
                                name,
                                def_line,
                                byte_start,
                                byte_end,
                                value,
                            } => {
                                let slice = authored
                                    .get(*byte_start..*byte_end)
                                    .map(str::to_owned)
                                    .unwrap_or_else(|| format!("{value}"));
                                (
                                    "single_var".to_owned(),
                                    *def_line,
                                    Some(name.clone()),
                                    slice,
                                )
                            }
                            cadio_design::AstOwnership::FormulaLocked { expr, line, .. } => {
                                ("formula_locked".to_owned(), *line, None, expr.clone())
                            }
                            cadio_design::AstOwnership::LoopLocked {
                                loop_line, expr, ..
                            } => ("loop_locked".to_owned(), *loop_line, None, expr.clone()),
                        };
                        AstOwnershipEntryInfo {
                            record_index,
                            record_id,
                            json_key: json_key.to_owned(),
                            kind,
                            line,
                            name,
                            expr,
                            value: ownership.value(),
                            editable: ownership.is_writable(),
                        }
                    })
                    .collect();
                Ok(AstOwnershipInfo {
                    active: true,
                    entries,
                })
            },
        )
        .off_tile(),
        command::<RustEditParams, RustEditInfo>(
            "ui.rust_edit",
            "Enter or exit inline Rust DSL editor mode in the Source pane",
            "Edit Rust DSL",
            Group::System,
            None,
            |_, params| {
                Ok(RustEditInfo {
                    editing: params.active.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<JumpSourceLineParams, JumpSourceLineInfo>(
            "ui.jump_source_line",
            "Open Rust DSL view and highlight the defining 1-based source line",
            "Jump to line",
            Group::System,
            None,
            |_, params| {
                if params.line == 0 {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1".to_owned(),
                    ));
                }
                Ok(JumpSourceLineInfo {
                    line: params.line,
                    open: true,
                })
            },
        )
        .off_tile(),
        command::<SourceScrubParams, SourceScrubInfo>(
            "ui.source_scrub",
            "Preview or commit a numeric literal edit in Document Program source",
            "Source scrub",
            Group::System,
            None,
            |_, params| {
                if params.line == Some(0) {
                    return Err(CommandError::InvalidParams(
                        "`line` must be >= 1 when specified".to_owned(),
                    ));
                }
                if let Some(value) = params.value
                    && !value.is_finite()
                {
                    return Err(CommandError::InvalidParams(
                        "`value` must be a finite number".to_owned(),
                    ));
                }
                if !params.commit
                    && params.line.is_none()
                    && params.nth.is_none()
                    && params.value.is_none()
                {
                    return Err(CommandError::Refused(
                        "specify a literal target (`line`, `nth`, `value`) or `commit: true`"
                            .to_owned(),
                    ));
                }
                Ok(SourceScrubInfo {
                    active: !params.commit,
                    line: params.line,
                    nth: params.nth,
                    value: params.value,
                    committed: false,
                })
            },
        )
        .off_tile(),
        command::<NoParams, SourceScrubCancelInfo>(
            "ui.source_scrub_cancel",
            "Cancel an active source literal scrub and restore the pre-scrub source text",
            "Cancel scrub",
            Group::System,
            None,
            |_, _| Ok(SourceScrubCancelInfo { cancelled: false }),
        )
        .off_tile(),
    ]);
}

use super::*;

/// Parameters for `ui.print_preview`: configure lightweight Z-sweep 3D print preview.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PrintPreviewParams {
    /// Enable or disable Z-sweep print preview. Omitting all fields toggles the mode.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Normalized sweep progress (`0.0..=1.0`) from build-plate `min_proj` to `max_proj`.
    #[serde(default)]
    pub progress: Option<f64>,
    /// Start or pause automatic layer sweep playback.
    #[serde(default)]
    pub playing: Option<bool>,
    /// Build axis (`"x"`, `"y"`, or `"z"`). Defaults to `"z"`.
    #[serde(default)]
    pub build_axis: Option<crate::session::SectionAxis>,
    /// Maximum overhang angle from vertical in degrees (`0.0..=90.0`). Defaults to `45.0`.
    #[serde(default)]
    pub limit_deg: Option<f64>,
}

/// Live Z-sweep print preview state and overhang evaluation summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PrintPreviewInfo {
    pub enabled: bool,
    pub progress: f64,
    pub playing: bool,
    pub build_axis: crate::session::SectionAxis,
    pub limit_deg: f64,
    pub min_proj: f64,
    pub max_proj: f64,
    pub current_height: f64,
    pub layer_height_mm: f64,
    pub total_height_mm: f64,
    pub worst_overhang_deg: f64,
    pub offending_faces: usize,
    pub offending_entities: std::collections::BTreeMap<String, Vec<u32>>,
}

/// The presentation the command wants.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ThemeInfo {
    pub theme: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetTextParams {
    /// The text the pane shows.
    pub text: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TextParams {
    /// A document written as records, as `doc.save` writes one. Absent means the pane's text.
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunResult {
    /// How many records were replayed.
    pub ran: usize,
    /// The features the document ends with, so a caller can see the effect.
    pub features: Vec<FeatureInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PickerInfo {
    /// Whether the document picker should be open after this call.
    pub open: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RunById {
    /// The identifier of the command to run.
    pub command: String,
}

/// The answer of a command run by name, passed through unchanged.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct RunOutcome {
    pub result: AnyJson,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PickerQueryParams {
    /// What the picker should be holding when it opens.
    pub query: String,
}

/// Parameters for `ui.switch_tab`: activate an open document tab by zero-based index.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SwitchTabParams {
    /// Zero-based document tab index to activate.
    pub index: usize,
}

/// Parameters for `ui.close_tab`: close an open document tab by zero-based index.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CloseTabParams {
    /// Zero-based document tab index to close; defaults to the active tab.
    #[serde(default)]
    pub index: Option<usize>,
    /// Discard unsaved edits in a dirty tab instead of asking for confirmation.
    #[serde(default)]
    pub discard: bool,
}

/// Parameters for `ui.open_tab`: open a document path in a tab (deduplicating open tabs).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenTabParams {
    /// Path to the `.cadio` document to open.
    pub path: String,
}

/// Result returned by document tab lifecycle commands (`ui.new_tab`, `ui.switch_tab`,
/// `ui.close_tab`, `ui.open_tab`).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabActionInfo {
    pub active: usize,
    pub count: usize,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub dirty: bool,
    pub switched: bool,
    pub created: bool,
    pub closed: bool,
}

/// One open document tab summary returned by `observe.tabs`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabSummaryInfo {
    pub index: usize,
    pub id: u64,
    pub title: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub dirty: bool,
    pub active: bool,
    pub features: usize,
}

/// Open document tab list returned by `observe.tabs`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabsInfo {
    pub active: usize,
    pub count: usize,
    pub tabs: Vec<TabSummaryInfo>,
}

/// Format a document tab/window title (`name[*] — filename.cadio`).
pub fn document_tab_title(session: &Session) -> String {
    let mut title = session.name().to_owned();
    if session.is_dirty() {
        title.push('*');
    }
    if let Some(path) = session.path()
        && let Some(name) = std::path::Path::new(path).file_name()
    {
        title.push_str(" — ");
        title.push_str(&name.to_string_lossy());
    }
    title
}

fn is_rust_dsl_path(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

pub(super) fn open_replayed_session(
    registry: &Registry,
    path: &str,
) -> Result<(Session, String), CommandError> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| CommandError::Refused(format!("cannot read {path}: {error}")))?;
    if is_rust_dsl_path(path) {
        let evaluated = cadio_design::eval_rust_dsl(&text).map_err(|error| {
            CommandError::Refused(format!("cannot evaluate Rust DSL {path}: {error}"))
        })?;
        let mut document = evaluated.document;
        if document.name.trim().is_empty()
            && let Some(stem) = std::path::Path::new(path)
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
        {
            document.name = stem.to_owned();
        }
        let mut replayed = replay_editable(registry, &document, ReplayLocation::file(path))
            .map_err(|error| CommandError::Refused(format!("cannot replay {path}: {error}")))?;
        replayed.set_rust_dsl_state(
            Some(text),
            Some(evaluated.bindings),
            evaluated.declared_params,
        );
        replayed.mark_saved(path.to_owned());
        replayed.view_mut().reset_inspection();
        crate::session::program::remember(path);
        return Ok((replayed, document.name));
    }
    let document = cadio_model::Document::parse(&text)
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    let mut replayed = replay_editable(registry, &document, ReplayLocation::file(path))
        .map_err(|error| CommandError::Refused(error.to_string()))?;
    replayed.mark_saved(path.to_owned());
    replayed.view_mut().reset_inspection();
    crate::session::program::remember(path);
    Ok((replayed, document.name))
}

/// Open a task card for a command.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskBeginParams {
    pub command: String,
    /// Optional parameter overrides merged into the seeded task parameters.
    #[serde(default)]
    pub params: Option<AnyJson>,
}

/// Change one parameter of the active task card.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskParamParams {
    pub key: String,
    pub value: AnyJson,
}

/// State of the shell's task card.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskInfo {
    pub open: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

/// Enable, disable, or toggle live pre-commit task preview.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskPreviewParams {
    /// Explicit preview toggle; absent flips the current preview setting.
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// Focus or clear one selection slot on the active task card.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TaskSlotParams {
    /// Target parameter slot key (e.g. `id`, `a`, `b`, or `edges`).
    pub key: String,
    /// Clear the slot's selection rather than merely focusing it.
    #[serde(default)]
    pub clear: bool,
}

/// Boolean toggle outcome shared by preview and box-select mode commands.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ToggleInfo {
    pub open: bool,
}

/// Viewport 3D direct-manipulation gizmo mode.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GizmoModeName {
    Dimension,
    Move,
    Rotate,
    Off,
}

/// Switch or cycle the active 3D gizmo mode (`dimension`, `move`, `rotate`, or `off`).
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoModeParams {
    #[serde(default)]
    pub mode: Option<GizmoModeName>,
}

/// Reported 3D gizmo mode.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoModeInfo {
    pub mode: String,
}

/// Drag one active 3D gizmo handle (`gizmo:*`) by `delta` along its axis.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoDragParams {
    pub handle: String,
    pub delta: f64,
    #[serde(default)]
    pub snap: bool,
}

/// Outcome of a 3D gizmo handle drag command.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoDragInfo {
    pub handle: String,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// Set one active 3D gizmo handle (`gizmo:*`) to an exact numeric value.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoSetParams {
    pub handle: String,
    pub value: f64,
}

/// Outcome of an exact 3D gizmo handle value set command.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GizmoSetInfo {
    pub handle: String,
    pub applied: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// Open the tree context menu for a feature.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeMenuParams {
    /// The feature whose actions the menu lists.
    pub id: String,
}

/// State of the browser tree context menu.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TreeMenuInfo {
    pub open: bool,
    pub id: String,
}

/// Switch the active desktop Ribbon tab.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabParams {
    /// Tab name (`Model`, `View`, or `Inspect`).
    pub tab: String,
}

/// Canonical Ribbon tab after switching.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TabInfo {
    pub tab: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TextPanelInfo {
    /// Whether the text pane should be open after this call.
    pub open: bool,
}

/// Parameters for `ui.sdk_snapshot`: inspect semantic controls registered in the
/// active window's live UI semantic registry.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SdkSnapshotParams {
    /// Optional case-insensitive substring matched against each control's `section`.
    #[serde(default)]
    pub section: Option<String>,
    /// Whether to include retained `offPage` controls (defaults to `true`).
    #[serde(default)]
    pub include_off_page: Option<bool>,
    /// Maximum number of components to return (`0` for unlimited; defaults to 100).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Semantic control snapshot returned by `ui.sdk_snapshot`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SdkSnapshotInfo {
    /// Whether a live UI semantic registry is attached to the active window.
    pub mounted: bool,
    /// Serialized semantic component entries.
    pub components: Vec<AnyJson>,
    /// Number of omitted components when truncated by `limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<usize>,
}

/// One semantic UI action step for `ui.sdk_act`.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SdkActStepParams {
    /// Target control ref (`"c1"`), `testId`, or label.
    #[serde(rename = "ref")]
    pub target: String,
    /// Optional row key when disambiguating repeated controls.
    #[serde(default)]
    pub row: Option<String>,
    /// Semantic action name (e.g. `"press"`, `"set"`, `"select"`, `"toggle"`).
    pub action: String,
    /// Optional positional JSON arguments passed to the semantic action.
    #[serde(default)]
    pub args: Vec<AnyJson>,
    /// Optional confirmation token for confirm-gated controls.
    #[serde(default)]
    pub confirm_token: Option<String>,
    /// Optional approval ID for host-approved controls.
    #[serde(default)]
    pub approval_id: Option<String>,
}

/// Parameters for `ui.sdk_act`: execute semantic UI steps on the live UI registry.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SdkActParams {
    /// Ordered semantic action steps to execute on the UI thread.
    pub steps: Vec<SdkActStepParams>,
    /// Continue executing remaining steps after an error (defaults to `false`).
    #[serde(default)]
    pub continue_on_error: bool,
}

/// Outcome returned by `ui.sdk_act`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SdkActInfo {
    /// Whether a live UI semantic registry is attached to the active window.
    pub mounted: bool,
    /// True when every executed step succeeded.
    pub ok: bool,
    /// Zero-based index of the first failing step when stopped early.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stopped_at: Option<usize>,
    /// Control refs that appeared during the batch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub appeared: Vec<String>,
    /// Semantic state changes observed during the batch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<AnyJson>,
    /// Per-step semantic action result objects.
    pub results: Vec<AnyJson>,
}

pub(crate) fn validate_sdk_act_params(params: &SdkActParams) -> Result<(), CommandError> {
    if params.steps.is_empty() {
        return Err(CommandError::InvalidParams(
            "`steps` must contain at least one semantic action step".to_owned(),
        ));
    }
    for (index, step) in params.steps.iter().enumerate() {
        if step.target.trim().is_empty() {
            return Err(CommandError::InvalidParams(format!(
                "`steps[{index}].ref` must not be empty"
            )));
        }
        if step.action.trim().is_empty() {
            return Err(CommandError::InvalidParams(format!(
                "`steps[{index}].action` must not be empty"
            )));
        }
    }
    Ok(())
}

/// Whether the comparison pane is open.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DiffPanelInfo {
    pub open: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct BomPanelInfo {
    /// Whether the bill of materials should be open after this call.
    pub open: bool,
}

pub(super) fn text(commands: &mut Vec<Command>) {
    commands.push(
        command::<SetTextParams, TextPanelInfo>(
            "ui.set_text",
            "Put text in the document pane",
            "Set text",
            Group::System,
            None,
            |_, params| {
                // The pane is interface state, so the command reports the answer and
                // the shell applies it. A caller can load a document without typing.
                Ok(TextPanelInfo {
                    open: !params.text.is_empty(),
                })
            },
        )
        .off_tile(),
    );
}

pub(super) fn panels(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, TextPanelInfo>(
            "ui.toggle_text",
            "Show or hide the document text",
            "Source",
            Group::Observe,
            Some("ctrl-e"),
            |ctx, _| {
                Ok(TextPanelInfo {
                    open: !ctx.ui.text_open,
                })
            },
        ),
        command::<NoParams, DiffPanelInfo>(
            "ui.toggle_diff",
            "Show or hide the version comparison",
            "Compare",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(DiffPanelInfo {
                    open: !ctx.ui.diff_open,
                })
            },
        ),
        command::<NoParams, BomPanelInfo>(
            "ui.toggle_bom",
            "Show or hide the bill of materials",
            "BOM",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(BomPanelInfo {
                    open: !ctx.ui.bom_open,
                })
            },
        ),
        command::<NoParams, MeasurePanelInfo>(
            "ui.toggle_measure",
            "Show or hide the exact B-Rep measure HUD",
            "Measure",
            Group::Observe,
            Some("m"),
            |ctx, _| {
                Ok(MeasurePanelInfo {
                    open: !ctx.ui.measure_open,
                })
            },
        ),
        // The theme was the one control that acted without a command: a bar button with an `on_click`
        // of its own, which no caller could press by name and no test could drive. It states the mode
        // it wants and the shell applies it, like every other `ui.*` toggle.
        command::<NoParams, ThemeInfo>(
            "ui.toggle_theme",
            "Switch between the light and dark presentation",
            "Theme",
            Group::System,
            None,
            |ctx, _| {
                Ok(ThemeInfo {
                    theme: if ctx.ui.theme == "dark" {
                        "light"
                    } else {
                        "dark"
                    }
                    .to_owned(),
                })
            },
        )
        .off_tile(),
        command::<TabParams, TabInfo>(
            "ui.tab",
            "Switch ribbon tab",
            "Tab",
            Group::System,
            None,
            |_ctx, params| {
                let canonical = match params.tab.trim().to_ascii_lowercase().as_str() {
                    "model" => "Model",
                    "view" => "View",
                    "inspect" => "Inspect",
                    _ => {
                        return Err(CommandError::Refused(format!(
                            "unknown ribbon tab `{}`; expected Model, View, or Inspect",
                            params.tab
                        )));
                    }
                };
                Ok(TabInfo {
                    tab: canonical.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, AgentPanelInfo>(
            "ui.toggle_agent",
            "Show or hide the agent journal",
            "Agent",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(AgentPanelInfo {
                    open: !ctx.ui.agent_open,
                })
            },
        ),
    ]);
}

pub(super) fn tools(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, PickerInfo>(
            "ui.switcher",
            "Choose a document from the app bar",
            "Documents",
            Group::Document,
            Some("ctrl-shift-o"),
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<NoParams, TabActionInfo>(
            "ui.new_tab",
            "Open a new blank document tab",
            "New document tab",
            Group::Document,
            Some("ctrl-n"),
            |_, _| {
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(&Session::new()),
                    path: None,
                    dirty: false,
                    switched: true,
                    created: true,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<SwitchTabParams, TabActionInfo>(
            "ui.switch_tab",
            "Activate an open document tab by zero-based index",
            "Switch tab",
            Group::Document,
            None,
            |ctx, params| {
                if params.index != 0 {
                    return Err(CommandError::Refused(format!(
                        "no document tab at index {}",
                        params.index
                    )));
                }
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<CloseTabParams, TabActionInfo>(
            "ui.close_tab",
            "Close an open document tab by zero-based index",
            "Close tab",
            Group::Document,
            None,
            |ctx, params| {
                if let Some(index) = params.index
                    && index != 0
                {
                    return Err(CommandError::Refused(format!(
                        "no document tab at index {index}"
                    )));
                }
                if ctx.session.is_dirty() && !params.discard {
                    return Err(CommandError::Refused(
                        "tab 0 has unsaved changes: save it, or close with discard: true"
                            .to_owned(),
                    ));
                }
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: true,
                })
            },
        )
        .off_tile(),
        command::<OpenTabParams, TabActionInfo>(
            "ui.open_tab",
            "Open a document in a tab or focus it if already open",
            "Open tab",
            Group::Document,
            None,
            |ctx, params| {
                if params.path.trim().is_empty() {
                    return Err(CommandError::Refused("path must not be empty".to_owned()));
                }
                let (replayed, _) = open_replayed_session(ctx.registry, &params.path)?;
                *ctx.session = replayed;
                Ok(TabActionInfo {
                    active: 0,
                    count: 1,
                    title: document_tab_title(ctx.session),
                    path: ctx.session.path().map(str::to_owned),
                    dirty: ctx.session.is_dirty(),
                    switched: false,
                    created: false,
                    closed: false,
                })
            },
        )
        .off_tile(),
        command::<RunById, RunOutcome>(
            "ui.palette_run",
            "Run a command the palette names",
            "Run",
            Group::System,
            None,
            |ctx, params| {
                let outcome = ctx
                    .registry
                    .call(
                        &params.command,
                        serde_json::json!({}),
                        &mut *ctx.session,
                        ctx.ui,
                    )
                    .map_err(|error| CommandError::Refused(error.to_string()))?;
                Ok(RunOutcome {
                    result: AnyJson(outcome.result),
                })
            },
        )
        .off_tile(),
        command::<NoParams, PickerInfo>(
            "ui.palette",
            "Find a command or a document",
            "Palette",
            Group::System,
            Some("ctrl-k"),
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<PickerQueryParams, PickerInfo>(
            "ui.picker_query",
            "Put a query in the document picker",
            "Picker query",
            Group::System,
            None,
            |_, _| Ok(PickerInfo { open: true }),
        )
        .off_tile(),
        command::<TaskBeginParams, TaskInfo>(
            "ui.task",
            "Open a task panel for a command",
            "Task",
            Group::System,
            None,
            |ctx, params| {
                if ctx.registry.get(&params.command).is_none() {
                    return Err(CommandError::UnknownCommand(params.command));
                }
                if let Some(AnyJson(ref overrides)) = params.params
                    && !overrides.is_object()
                {
                    return Err(CommandError::InvalidParams(
                        "`params` must be an object".to_owned(),
                    ));
                }
                Ok(TaskInfo {
                    open: true,
                    command: Some(params.command),
                })
            },
        )
        .off_tile(),
        command::<TaskParamParams, TaskInfo>(
            "ui.task_param",
            "Change a parameter of the open task",
            "Task param",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: true,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, TaskInfo>(
            "ui.task_commit",
            "Commit the open task",
            "Commit task",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: false,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<NoParams, TaskInfo>(
            "ui.task_cancel",
            "Cancel the open task",
            "Cancel task",
            Group::System,
            None,
            |_, _| {
                Ok(TaskInfo {
                    open: false,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<TaskPreviewParams, ToggleInfo>(
            "ui.task_preview",
            "Toggle or set live pre-commit preview on the active task card",
            "Preview",
            Group::System,
            None,
            |_, params| {
                Ok(ToggleInfo {
                    open: params.enabled.unwrap_or(true),
                })
            },
        )
        .off_tile(),
        command::<TaskSlotParams, TaskInfo>(
            "ui.task_slot",
            "Focus or clear one selection slot on the active task card",
            "Task slot",
            Group::System,
            None,
            |_, params| {
                if params.key.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`key` must name a non-empty task slot".to_owned(),
                    ));
                }
                Ok(TaskInfo {
                    open: true,
                    command: None,
                })
            },
        )
        .off_tile(),
        command::<GizmoModeParams, GizmoModeInfo>(
            "ui.gizmo_mode",
            "Switch or cycle 3D direct manipulation gizmo mode (dimension, move, rotate, off)",
            "Gizmo",
            Group::View,
            Some("g"),
            |_, params| {
                let mode = match params.mode {
                    Some(GizmoModeName::Dimension) => "dimension",
                    Some(GizmoModeName::Move) => "move",
                    Some(GizmoModeName::Rotate) => "rotate",
                    Some(GizmoModeName::Off) => "off",
                    None => "move",
                };
                Ok(GizmoModeInfo {
                    mode: mode.to_owned(),
                })
            },
        )
        .off_tile(),
        command::<GizmoDragParams, GizmoDragInfo>(
            "ui.gizmo_drag",
            "Drag an active 3D viewport gizmo handle along its manipulation axis",
            "Drag gizmo",
            Group::System,
            None,
            |_, params| {
                if params.handle.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`handle` must name an active gizmo handle".to_owned(),
                    ));
                }
                if !params.delta.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "`delta` must be a finite number".to_owned(),
                    ));
                }
                let _ = params.snap;
                Ok(GizmoDragInfo {
                    handle: params.handle,
                    applied: false,
                    value: None,
                })
            },
        )
        .off_tile(),
        command::<GizmoSetParams, GizmoSetInfo>(
            "ui.gizmo_set",
            "Set an active 3D viewport gizmo handle to an exact numeric value",
            "Set gizmo",
            Group::System,
            None,
            |_, params| {
                if params.handle.trim().is_empty() {
                    return Err(CommandError::InvalidParams(
                        "`handle` must name an active gizmo handle".to_owned(),
                    ));
                }
                if !params.value.is_finite() {
                    return Err(CommandError::InvalidParams(
                        "`value` must be a finite number".to_owned(),
                    ));
                }
                Ok(GizmoSetInfo {
                    handle: params.handle,
                    applied: false,
                    value: None,
                })
            },
        )
        .off_tile(),
        command::<TreeMenuParams, TreeMenuInfo>(
            "ui.tree_menu",
            "Open the context menu for a feature",
            "Tree menu",
            Group::System,
            None,
            |ctx, params| {
                if !ctx
                    .session
                    .features()
                    .iter()
                    .any(|feature| feature.id == params.id)
                {
                    return Err(CommandError::Refused(format!("no feature `{}`", params.id)));
                }
                Ok(TreeMenuInfo {
                    open: true,
                    id: params.id,
                })
            },
        )
        .off_tile(),
        command::<ViewportMenuParams, ViewportMenuInfo>(
            "ui.viewport_menu",
            "Open the contextual viewport menu",
            "Viewport menu",
            Group::System,
            None,
            |_, _| Ok(ViewportMenuInfo { open: true }),
        )
        .off_tile(),
        command::<SdkSnapshotParams, SdkSnapshotInfo>(
            "ui.sdk_snapshot",
            "Snapshot live semantic UI controls in the mounted window",
            "SDK snapshot",
            Group::System,
            None,
            |_, _| {
                Ok(SdkSnapshotInfo {
                    mounted: false,
                    components: Vec::new(),
                    more: None,
                })
            },
        )
        .off_tile(),
        command::<SdkActParams, SdkActInfo>(
            "ui.sdk_act",
            "Execute semantic UI control actions in the mounted window",
            "SDK act",
            Group::System,
            None,
            |_, params| {
                validate_sdk_act_params(&params)?;
                Ok(SdkActInfo {
                    mounted: false,
                    ok: false,
                    stopped_at: Some(0),
                    appeared: Vec::new(),
                    changes: Vec::new(),
                    results: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<PrintPreviewParams, PrintPreviewInfo>(
            "ui.print_preview",
            "Toggle or scrub lightweight Z-sweep 3D print preview with overhang face highlighting",
            "Print Preview",
            Group::View,
            None,
            |_, params| {
                if let Some(progress) = params.progress
                    && !(progress.is_finite() && (0.0..=1.0).contains(&progress))
                {
                    return Err(CommandError::InvalidParams(
                        "`progress` must be finite and within 0.0..=1.0".to_owned(),
                    ));
                }
                if let Some(limit_deg) = params.limit_deg
                    && !(limit_deg.is_finite() && (0.0..=90.0).contains(&limit_deg))
                {
                    return Err(CommandError::InvalidParams(
                        "`limit_deg` must be finite and within 0.0..=90.0".to_owned(),
                    ));
                }
                let enabled = params.enabled.unwrap_or(
                    params.progress.is_some()
                        || params.playing.is_some()
                        || params.build_axis.is_some()
                        || params.limit_deg.is_some(),
                );
                Ok(PrintPreviewInfo {
                    enabled,
                    progress: params.progress.unwrap_or(1.0),
                    playing: params.playing.unwrap_or(false) && enabled,
                    build_axis: params.build_axis.unwrap_or(crate::session::SectionAxis::Z),
                    limit_deg: params.limit_deg.unwrap_or(45.0),
                    min_proj: 0.0,
                    max_proj: 0.0,
                    current_height: 0.0,
                    layer_height_mm: 0.0,
                    total_height_mm: 0.0,
                    worst_overhang_deg: 0.0,
                    offending_faces: 0,
                    offending_entities: std::collections::BTreeMap::new(),
                })
            },
        )
        .off_tile(),
    ]);
}

pub(super) fn picker(commands: &mut Vec<Command>) {
    commands.push(command::<NoParams, PickerInfo>(
        "ui.picker",
        "Choose a document to open",
        "Open",
        Group::Document,
        Some("ctrl-o"),
        |_, _| Ok(PickerInfo { open: true }),
    ));
}

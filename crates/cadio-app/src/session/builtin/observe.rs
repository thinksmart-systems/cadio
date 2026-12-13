use super::*;

/// What a document evaluates to, in one answer for a person and for a caller.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReportInfo {
    pub source: String,
    pub bodies: usize,
    pub faces: usize,
    pub edges: usize,
    pub vertices: usize,
    pub volume: Option<f64>,
    pub mass_unavailable: std::collections::BTreeMap<String, String>,
    pub area: Option<f64>,
    /// How the kernel's capabilities are demonstrated, in one line.
    pub evidence: String,
    /// What the supported capabilities cover, because a supported capability is a
    /// claim and a claim without its closure is too wide.
    pub claims: Vec<String>,
    /// Every capability the kernel cannot do, in the matrix's own words — not only the ones
    /// this document asked for: a refusal is stated before it is needed, so a person can see
    /// what the build will not do.
    pub refusals: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommandInfo {
    pub id: String,
    pub label: String,
    pub short: String,
    pub group: String,
    pub shortcut: Option<String>,
    pub params: AnyJson,
    pub result: AnyJson,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct CommandList {
    pub commands: Vec<CommandInfo>,
}

/// The saved form of a document, as a reader and an agent see it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProgramInfo {
    /// The document's canonical text: its authored history and what each command
    /// created. No display geometry, no session state.
    pub text: String,
    /// A content digest of that text: what a version is named by.
    pub digest: String,
    pub records: usize,
}

/// A control to press, by the name it publishes.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PressParams {
    /// The published name, as `observe.handles` reports it.
    pub name: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PressResult {
    /// The control that was pressed.
    pub name: String,
    /// The command it runs.
    pub command: String,
    /// What that command returned.
    pub result: AnyJson,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DocumentInfo {
    pub name: String,
    /// The unit this document is written in, so an observer reads a dimension the
    /// same way the person at the window does.
    pub unit: String,
    /// Where the document is saved, if it has been.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub source: String,
    pub revision: u64,
    pub undo_depth: usize,
    pub redo_depth: usize,
    pub dirty: bool,
    pub features: Vec<FeatureInfo>,
    /// How many features the model is built from. Anything after this is
    /// rolled back: still in the document, not computed, not on screen.
    pub rollback: usize,
    /// The feature being built, if any.
    pub pending: Option<PendingInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FeatureInfo {
    pub id: String,
    pub name: String,
    pub suppressed: bool,
    /// Whether the feature is hidden from the viewport while staying in the model — how an imported
    /// assembly's definition is kept: it is the part, and the file places copies of it.
    pub hidden: bool,
    /// Edge length in world units.
    pub size: f32,
    /// How many faces the kernel body has. Absent while the feature is fixture
    /// geometry, so a reader can never mistake one for the other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub faces: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edges: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vertices: Option<usize>,
    /// Where the body sits in the document.
    pub placement: Placement,
    /// Volume of the kernel body, in model units cubed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mass_unavailable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    /// Where the body balances. Absent for a body with a curved face: a centroid measured on a
    /// mesh would move with the mesh, so the kernel refuses one instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub centroid: Option<[f64; 3]>,
    /// The inertia tensor about that centroid, for unit density: the diagonal is the resistance to
    /// turning about each axis. Absent under the same closure as `centroid`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<[[f64; 3]; 3]>,
    /// Persistent 2D sketch constraints attached to this feature, when non-empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub constraints: Vec<crate::session::sketch_constraints::SketchConstraint>,
    /// Construction datum geometry (`plane` or `axis`), when this feature is a datum.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub datum: Option<crate::session::DatumGeometry>,
}

impl FeatureInfo {
    pub(super) fn of(feature: &crate::session::Feature) -> Self {
        let measured = feature.measured_volume();
        let moments = feature.moments();
        Self {
            id: feature.id.clone(),
            name: feature.name.clone(),
            suppressed: feature.suppressed,
            hidden: feature.hidden,
            size: feature.size,
            placement: feature.placement,
            faces: feature.face_count(),
            edges: feature.edge_count(),
            vertices: feature.vertex_count(),
            volume: measured.as_ref().ok().copied(),
            mass_unavailable: feature.body.as_ref().and(measured.err()),
            area: feature.area(),
            centroid: moments.map(|(centre, _)| centre),
            inertia: moments.map(|(_, inertia)| inertia),
            constraints: feature.sketch_constraints.clone(),
            datum: feature.datum.clone(),
        }
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct UiInfo {
    pub theme: String,
    /// Where the viewport was painted, in logical window points.
    pub viewport: Option<[f32; 4]>,
    /// The camera the view commands move.
    pub camera: Option<CameraInfo>,
    /// Active projection mode (`perspective` or `orthographic`).
    pub projection: String,
    /// Live 3D section plane state.
    pub section: SectionInfo,
    /// The committed picks, and what the pointer is over.
    pub selection: Vec<PickInfo>,
    pub preselect: Option<PickInfo>,
    pub pick_filter: String,
    /// Whether the sheet draws its grid.
    pub grid: bool,
    /// How the sheet presents the model.
    pub display: String,
    /// Active viewport studio shading material preset.
    pub material: String,
    /// Display-only radial assembly explode percentage (`0.0..=100.0`).
    pub explode: f32,
    /// Display-only isolated feature ID, when active.
    pub isolated: Option<String>,
    pub handle_count: usize,
    /// Active or latest background document rebuild progress, when available.
    pub rebuild: Option<crate::session::rebuild::RebuildProgress>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct HandleList {
    pub handles: Vec<HandleInfo>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ObserveParams {
    /// Only report handles whose name starts with this prefix.
    pub prefix: Option<String>,
}

pub(crate) fn report_info(session: &Session) -> Result<ReportInfo, String> {
    let product = crate::session::mass::ProductMetrics::measure(session)?;
    let matrix = cadio_kernel::matrix();
    let (claims, refusals) = report_capabilities(&matrix);
    let matches_reference = matrix.iter().any(|(_, support)| {
        matches!(
            support,
            cadio_kernel::Support::Supported(cadio_kernel::Evidence::ReferenceMatched)
        )
    });
    let differs = matrix.iter().any(|(_, support)| {
        matches!(
            support,
            cadio_kernel::Support::Supported(cadio_kernel::Evidence::ComparedAndDiffers)
        )
    });
    let evidence = match (matches_reference, differs) {
        (true, true) => {
            "reference-matched where every compared field agrees with analytic observations, \
             compared-and-differs where structure differs by a recorded design choice \
             (see the capability register), invariant-only elsewhere"
                .to_owned()
        }
        (true, false) => {
            "reference-matched where analytic observations exist, invariant-only elsewhere"
                .to_owned()
        }
        (false, true) => {
            "compared-and-differs where analytic observations exist, invariant-only elsewhere"
                .to_owned()
        }
        (false, false) => "invariant-only: no recorded analytic observations yet".to_owned(),
    };
    Ok(ReportInfo {
        source: match session.source() {
            Source::Empty => "empty".to_owned(),
            Source::Kernel => "kernel".to_owned(),
            Source::Fixture => "fixture".to_owned(),
            Source::Mixed => "kernel + fixture".to_owned(),
        },
        bodies: product.bodies,
        faces: product.faces,
        edges: product.edges,
        vertices: product.vertices,
        volume: product.volume.value(),
        mass_unavailable: product.volume.unavailable,
        area: product.area,
        evidence,
        claims,
        refusals,
    })
}

pub(super) fn system(commands: &mut Vec<Command>) {
    commands.extend([
        command::<PressParams, PressResult>(
            "system.press",
            "Press a control by name",
            "Press",
            Group::System,
            None,
            |ctx, params| {
                let handle = ctx
                    .ui
                    .handles
                    .iter()
                    .find(|handle| handle.name == params.name)
                    .ok_or_else(|| {
                        CommandError::Refused(format!("no control is named `{}`", params.name))
                    })?;
                // Furniture has a name and a rectangle but no command, and
                // pressing it would be a lie, so it is refused by name.
                let command = handle.command.clone().ok_or_else(|| {
                    CommandError::Refused(format!(
                        "`{}` is furniture: it does not run a command",
                        params.name
                    ))
                })?;
                // A disabled control says what it would run and why it cannot
                // run now, so a caller is never left guessing.
                if !handle.enabled {
                    return Err(CommandError::Refused(format!(
                        "`{}` is disabled: `{command}` cannot run now",
                        params.name
                    )));
                }
                let name = params.name;
                let call_params = handle
                    .params
                    .clone()
                    .filter(|params| !params.is_null())
                    .unwrap_or_else(|| serde_json::json!({}));
                let outcome =
                    ctx.registry
                        .call(&command, call_params, &mut *ctx.session, ctx.ui)?;
                Ok(PressResult {
                    name,
                    command,
                    result: AnyJson(outcome.result),
                })
            },
        )
        .off_tile(),
        command::<NoParams, CommandList>(
            "system.commands",
            "List commands",
            "List",
            Group::System,
            None,
            |ctx, _| {
                Ok(CommandList {
                    commands: ctx
                        .registry
                        .commands()
                        .iter()
                        .map(|command| CommandInfo {
                            id: command.id.to_owned(),
                            label: command.label.to_owned(),
                            short: command.short.to_owned(),
                            group: command.group.label().to_owned(),
                            shortcut: command.shortcut.map(str::to_owned),
                            params: AnyJson(command.params_schema()),
                            result: AnyJson(command.result_schema()),
                        })
                        .collect(),
                })
            },
        ),
        command::<NoParams, ProgramInfo>(
            "observe.program",
            "Observe document program",
            "Program",
            Group::Observe,
            None,
            |ctx, _| {
                let document = crate::session::program::save(ctx.session);
                Ok(ProgramInfo {
                    digest: document.digest().to_string(),
                    text: document.to_text(),
                    records: document.program.len(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, DocumentInfo>(
            "observe.document",
            "Observe document",
            "Document",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(DocumentInfo {
                    name: ctx.session.name().to_owned(),
                    unit: ctx.session.unit().as_str().to_owned(),
                    source: match ctx.session.source() {
                        Source::Empty => "empty".to_owned(),
                        Source::Kernel => "kernel".to_owned(),
                        Source::Fixture => "fixture".to_owned(),
                        Source::Mixed => "kernel + fixture".to_owned(),
                    },
                    revision: ctx.session.revision(),
                    undo_depth: ctx.session.undo_depth(),
                    redo_depth: ctx.session.redo_depth(),
                    dirty: ctx.session.is_dirty(),
                    features: ctx.session.features().iter().map(FeatureInfo::of).collect(),
                    path: ctx.session.path().map(str::to_owned),
                    rollback: ctx.session.rollback(),
                    pending: pending_info(ctx.session),
                })
            },
        ),
        command::<NoParams, UiInfo>(
            "observe.ui",
            "Observe interface",
            "Interface",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(UiInfo {
                    theme: ctx.ui.theme.to_owned(),
                    viewport: ctx.ui.viewport,
                    camera: ctx.ui.camera.map(|camera| CameraInfo {
                        target: camera.target,
                        distance: camera.distance,
                        yaw: camera.yaw,
                        pitch: camera.pitch,
                    }),
                    projection: projection_label(ctx.session.view().camera().projection())
                        .to_owned(),
                    section: section_info(ctx.session),
                    selection: selection_info(ctx.session).picks,
                    preselect: selection_info(ctx.session).preselect,
                    pick_filter: selection_info(ctx.session).filter,
                    grid: ctx.ui.grid,
                    display: ctx.ui.display.label().to_owned(),
                    material: ctx.session.view().material().label().to_owned(),
                    explode: ctx.session.view().explode(),
                    isolated: ctx.session.view().isolated().map(str::to_owned),
                    handle_count: ctx.ui.handles.len(),
                    rebuild: ctx.ui.rebuild.clone(),
                })
            },
        ),
        command::<NoParams, TabsInfo>(
            "observe.tabs",
            "Observe open document tabs and active tab index",
            "Tabs",
            Group::Observe,
            None,
            |ctx, _| {
                Ok(TabsInfo {
                    active: 0,
                    count: 1,
                    tabs: vec![TabSummaryInfo {
                        index: 0,
                        id: 1,
                        title: document_tab_title(ctx.session),
                        name: ctx.session.name().to_owned(),
                        path: ctx.session.path().map(str::to_owned),
                        dirty: ctx.session.is_dirty(),
                        active: true,
                        features: ctx.session.features().len(),
                    }],
                })
            },
        )
        .off_tile(),
        command::<ClashParams, ClashResult>(
            "observe.clash",
            "Evaluate pairwise geometric interference across active bodies",
            "Clash",
            Group::Observe,
            None,
            |ctx, params| {
                let report = ctx
                    .session
                    .evaluate_clashes(params.a.as_deref(), params.b.as_deref())
                    .map_err(CommandError::Refused)?;
                let highlight = params.highlight != Some(false);
                if highlight {
                    ctx.session
                        .apply_clash_highlight(report.entities.clone(), params.a, params.b);
                }
                Ok(ClashResult {
                    highlighted: highlight && !report.entities.is_empty(),
                    clashes: report.clashes,
                    entities: report.entities,
                })
            },
        )
        .off_tile(),
        command::<NoParams, MeasureReport>(
            "observe.measure",
            "Measure exact B-Rep geometry of the current selection",
            "Measure",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.measure_selection()),
        )
        .off_tile(),
        command::<ObserveParams, HandleList>(
            "observe.handles",
            "Observe handles",
            "Handles",
            Group::Observe,
            None,
            |ctx, params| {
                let handles = ctx
                    .ui
                    .handles
                    .iter()
                    .filter(|handle| match &params.prefix {
                        Some(prefix) => handle.name.starts_with(prefix.as_str()),
                        None => true,
                    })
                    .cloned()
                    .collect();
                Ok(HandleList { handles })
            },
        ),
    ]);
}

pub(super) fn reports(commands: &mut Vec<Command>) {
    commands.extend([
        command::<NoParams, ReportInfo>(
            "observe.report",
            "What the document evaluates to",
            "Report",
            Group::Observe,
            None,
            |ctx, _| report_info(ctx.session).map_err(CommandError::Refused),
        )
        .off_tile(),
        command::<SketchReportParams, SketchReportResult>(
            "observe.sketch",
            "Report the drawn outlines: points, arcs, dimensions and area",
            "Outline report",
            Group::Observe,
            None,
            |ctx, params| {
                let mut sketches = ctx.session.sketches();
                if let Some(id) = params.id.as_deref() {
                    sketches.retain(|sketch| sketch.id == id);
                    if sketches.is_empty() {
                        return Err(CommandError::Refused(format!(
                            "`{id}` is not a drawn outline"
                        )));
                    }
                }
                Ok(SketchReportResult {
                    sketches,
                    constraints: Vec::new(),
                    construction: 0,
                    projected: 0,
                    edit_target: None,
                    constraint_status: None,
                    dof: None,
                    conflicting_constraints: Vec::new(),
                })
            },
        )
        .off_tile(),
        command::<NoParams, Vec<BomRow>>(
            "observe.bom",
            "Observe the bill of materials",
            "BOM",
            Group::Observe,
            None,
            |ctx, _| Ok(ctx.session.bom()),
        )
        .off_tile(),
    ]);
}

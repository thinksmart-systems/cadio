use super::*;

/// Compact geometry summary of what a document evaluates to.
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
}

/// Static kernel capability matrix: evidence level, supported closures, and refused capabilities.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CapabilitiesInfo {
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
        Self::from_measurements(feature, measured, feature.area(), moments)
    }

    pub(super) fn of_in(session: &Session, feature: &crate::session::Feature) -> Self {
        let measured = session.feature_measured_volume(feature);
        let moments = session.feature_moments(feature);
        Self::from_measurements(feature, measured, session.feature_area(feature), moments)
    }

    fn from_measurements(
        feature: &crate::session::Feature,
        measured: Result<f64, String>,
        area: Option<f64>,
        moments: Option<([f64; 3], [[f64; 3]; 3])>,
    ) -> Self {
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
            area,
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
    /// Whether viewport Pin-to-Agent annotation mode is currently active.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pin_mode: bool,
    /// Active GPU-picked face target awaiting a user comment in Pin mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_pin: Option<crate::agent::PinTarget>,
    /// Structured spatial pin annotations dispatched to the Agent channel.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pin_annotations: Vec<crate::agent::PinAnnotation>,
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
    })
}

pub(crate) fn capabilities_info() -> CapabilitiesInfo {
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
    CapabilitiesInfo {
        evidence,
        claims,
        refusals,
    }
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
                    features: ctx
                        .session
                        .features()
                        .iter()
                        .map(|feature| FeatureInfo::of_in(ctx.session, feature))
                        .collect(),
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
                    material: ctx.session.view().material_name().to_owned(),
                    explode: ctx.session.view().explode(),
                    isolated: ctx.session.view().isolated().map(str::to_owned),
                    handle_count: ctx.ui.handles.len(),
                    rebuild: ctx.ui.rebuild.clone(),
                    pin_mode: ctx.ui.pin_mode,
                    active_pin: ctx.ui.active_pin.clone(),
                    pin_annotations: ctx.ui.pin_annotations.clone(),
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
        command::<NoParams, CapabilitiesInfo>(
            "observe.capabilities",
            "Static kernel capability matrix: evidence level, supported closures, and refusals",
            "Capabilities",
            Group::Observe,
            None,
            |_, _| Ok(capabilities_info()),
        )
        .off_tile(),
        command::<super::topology::TopologyParams, super::topology::TopologyResult>(
            "observe.topology",
            "Paginated B-Rep sub-topology (faces, edges, vertices) with stable entity IDs",
            "Topology",
            Group::Observe,
            None,
            |ctx, params| super::topology::observe_topology(ctx.session, &params),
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
                let (constraint_status, dof, conflicting_constraints, redundant_constraints) =
                    if let [single] = sketches.as_slice() {
                        (
                            single.constraint_status.clone(),
                            single.dof,
                            single.conflicting_constraints.clone(),
                            single.redundant_constraints.clone(),
                        )
                    } else {
                        (None, None, Vec::new(), Vec::new())
                    };
                Ok(SketchReportResult {
                    sketches,
                    constraints: Vec::new(),
                    construction: 0,
                    projected: 0,
                    edit_target: None,
                    constraint_status,
                    dof,
                    conflicting_constraints,
                    redundant_constraints,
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
        command::<FactsParams, FactsResult>(
            "observe.facts",
            "Compile exact B-Rep geometric facts (planes, bores/bosses, symmetry, wall thickness)",
            "Facts",
            Group::Observe,
            None,
            |ctx, params| compile_session_facts(ctx.session, params.id.as_deref()),
        )
        .off_tile(),
        command::<LintParams, LintResult>(
            "observe.lint",
            "Run deterministic B-Rep validity, wall-thickness, and assembly contact-graph checks",
            "Lint",
            Group::Observe,
            None,
            |ctx, params| lint_session(ctx.session, &params),
        )
        .off_tile(),
        command::<super::observe_fea::StressEstimateParams, super::observe_fea::StressEstimateResult>(
            "observe.stress_estimate",
            "Run early-warning single-part linear-elastic static FEA stress estimation",
            "Stress estimate",
            Group::Observe,
            None,
            |ctx, params| super::observe_fea::evaluate_stress_estimate(ctx.session, &params),
        )
        .off_tile(),
    ]);
    super::review_sheet::register(commands);
}

/// Parameters for `observe.facts`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FactsParams {
    /// Optional feature/body ID to inspect; omit to inspect all active visible bodies.
    #[serde(default)]
    pub id: Option<String>,
}

/// Merged coplanar planar face summary returned by `observe.facts`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct PlaneFactInfo {
    pub orientation: String,
    pub normal: [f64; 3],
    pub offset: f64,
    pub area: f64,
    pub centroid: [f64; 3],
    pub span: [f64; 2],
    pub face_count: usize,
}

/// Merged coaxial cylindrical feature summary returned by `observe.facts`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct CylinderFactInfo {
    /// `"bore"` or `"boss"`.
    pub kind: String,
    pub diameter: f64,
    pub radius: f64,
    pub axis: [f64; 3],
    pub center: [f64; 3],
    pub height: f64,
    pub angular_span: f64,
    /// Trimmed area of this connected cylindrical wall in square millimetres.
    pub area: Option<f64>,
    pub face_count: usize,
}

/// Mirror-symmetry flags about the body bounding-box midplanes.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SymmetryFactsInfo {
    pub x: bool,
    pub y: bool,
    pub z: bool,
}

/// Exact wall-thickness percentiles.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct WallThicknessInfo {
    pub min: f64,
    pub p01: f64,
    pub median: f64,
}

/// Compiled geometric fact sheet for one placed body.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct BodyFactsInfo {
    pub id: String,
    pub name: String,
    pub bounds: [[f64; 3]; 2],
    pub planes: Vec<PlaneFactInfo>,
    pub cylinders: Vec<CylinderFactInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symmetry: Option<SymmetryFactsInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall_thickness: Option<WallThicknessInfo>,
}

/// Result of `observe.facts`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct FactsResult {
    pub bodies: Vec<BodyFactsInfo>,
    /// Semantic weld symbol callouts (AWS A2.4 / ISO 2553) attached to the document.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weld_callouts: Vec<cadio_model::WeldCallout>,
}

/// Parameters for `observe.lint`.
#[derive(Debug, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LintParams {
    /// Optional minimum wall thickness threshold; emits a finding when any body wall is thinner.
    #[serde(default)]
    pub min_wall: Option<f64>,
    /// Optional maximum surface gap classified as `CONTACT` (default `1e-3`).
    #[serde(default)]
    pub contact_tol: Option<f64>,
    /// Optional maximum surface gap classified as `NEAR_GAP` (default `0.25`).
    #[serde(default)]
    pub near_tol: Option<f64>,
    /// Include the full contact graph even when the assembly is clean.
    #[serde(default)]
    pub include_contacts: Option<bool>,
    /// Check that all visible bodies form a single connected component, emitting
    /// `floating_body` / `disconnected_component` findings when `component_count > 1`.
    #[serde(default)]
    pub check_connectivity: Option<bool>,
    /// Optional surface-gap tolerance used for connectivity edges (defaults to `contact_tol`).
    #[serde(default)]
    pub connectivity_tol: Option<f64>,
    /// Optional maximum 3D-printing overhang angle from vertical in degrees (0..=90).
    #[serde(default)]
    pub max_overhang_deg: Option<f64>,
    /// Build axis for `max_overhang_deg` (`"x"`, `"y"`, `"z"`, `"-x"`, `"-y"`, `"-z"`; default `"z"`).
    #[serde(default)]
    pub build_axis: Option<String>,
    /// Optional minimum internal vertical corner fillet radius for CNC milling.
    #[serde(default)]
    pub min_internal_fillet: Option<f64>,
    /// Primary CNC tool axis (`"x"`, `"y"`, `"z"`, `"-x"`, `"-y"`, `"-z"`; default `"z"`).
    #[serde(default)]
    pub tool_axis: Option<String>,
    /// Check for CNC undercuts against `tool_axes` (or `[tool_axis]` / `["z"]`).
    #[serde(default)]
    pub check_undercuts: Option<bool>,
    /// Multi-setup CNC tool approach axes for `check_undercuts`.
    #[serde(default)]
    pub tool_axes: Option<Vec<String>>,
    /// Optional maximum CNC pocket/hole/slot depth-to-width aspect ratio.
    #[serde(default)]
    pub max_pocket_aspect_ratio: Option<f64>,
    /// Optional 3D-printing process preset (`"fdm"`, `"sla"`, `"sls"`) for assembly clearance checks.
    #[serde(default)]
    pub print_process: Option<String>,
    /// Evaluate DFM rules declared on parts in the active Rust DSL source (default `true`).
    #[serde(default)]
    pub check_declared_dfm: Option<bool>,
}

/// One deterministic defect finding reported by `observe.lint`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct LintFinding {
    pub code: String,
    pub severity: String,
    pub message: String,
    pub bodies: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

/// Pairwise assembly contact edge reported by `observe.lint`.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ContactEdgeInfo {
    pub a: String,
    pub b: String,
    /// One of `"INTERSECTING"`, `"CONTACT"`, `"NEAR_GAP"`, `"DISJOINT"`, `"UNVERIFIED"`.
    pub state: String,
    pub gap: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gap_is_lower_bound: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_volume: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_depth: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub overlap_approximate: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overlap_resolution: Option<f64>,
}

/// Compact result of `observe.lint` (serializes to `{"clean":true}` when zero defects exist).
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct LintResult {
    pub clean: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub findings: Vec<LintFinding>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub contacts: Vec<ContactEdgeInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub touching_body_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub floating_bodies: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mated_with_air_gap: Vec<[String; 2]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mated_unverified: Vec<[String; 2]>,
}

fn compile_session_facts(session: &Session, id: Option<&str>) -> Result<FactsResult, CommandError> {
    let tolerance = cadio_model::Tolerance::default();
    let active = session
        .visible_placements()
        .map_err(CommandError::Refused)?;
    let selected: Vec<crate::session::links::PlacedBody<'_>> = if let Some(target) = id {
        let matched: Vec<_> = active
            .into_iter()
            .filter(|pb| pb.feature.id == target)
            .collect();
        if matched.is_empty() {
            return Err(CommandError::Refused(format!(
                "`{target}` is not an active visible body"
            )));
        }
        matched
    } else {
        active
    };

    let mut bodies = Vec::with_capacity(selected.len());
    for placed_entry in selected {
        let placed = placed_entry.placement.apply_body(placed_entry.body);
        let facts = cadio_kernel::facts::compile_body_facts(&placed, tolerance);
        bodies.push(BodyFactsInfo {
            id: placed_entry.feature.id.clone(),
            name: placed_entry.feature.name.clone(),
            bounds: facts.bounds,
            planes: facts
                .planes
                .into_iter()
                .map(|p| PlaneFactInfo {
                    orientation: p.orientation,
                    normal: p.normal,
                    offset: p.offset,
                    area: p.area,
                    centroid: p.centroid,
                    span: p.span,
                    face_count: p.face_count,
                })
                .collect(),
            cylinders: facts
                .cylinders
                .into_iter()
                .map(|c| CylinderFactInfo {
                    kind: match c.kind {
                        cadio_kernel::facts::CylinderKind::Bore => "bore".to_owned(),
                        cadio_kernel::facts::CylinderKind::Boss => "boss".to_owned(),
                    },
                    diameter: c.diameter,
                    radius: c.radius,
                    axis: c.axis,
                    center: c.center,
                    height: c.height,
                    angular_span: c.angular_span,
                    area: c.area,
                    face_count: c.face_count,
                })
                .collect(),
            symmetry: facts.symmetry.map(|s| SymmetryFactsInfo {
                x: s.x,
                y: s.y,
                z: s.z,
            }),
            wall_thickness: facts.wall_thickness.map(|w| WallThicknessInfo {
                min: w.min,
                p01: w.p01,
                median: w.median,
            }),
        });
    }

    Ok(FactsResult {
        bodies,
        weld_callouts: session.weld_callouts().to_vec(),
    })
}

fn lint_body_checks(
    id: &str,
    body: &cadio_model::Body,
    min_wall: Option<f64>,
    tolerance: cadio_model::Tolerance,
    findings: &mut Vec<LintFinding>,
) {
    if let Err(err) = cadio_kernel::validate::validate(body) {
        findings.push(LintFinding {
            code: "invalid_body".to_owned(),
            severity: "error".to_owned(),
            message: format!("body `{id}` failed B-Rep validation: {err:?}"),
            bodies: vec![id.to_owned()],
            value: None,
        });
    }
    if let Some(min_wall_limit) = min_wall {
        match cadio_kernel::wall::min_wall(body, tolerance) {
            Ok(wall) if wall.thickness < min_wall_limit => {
                findings.push(LintFinding {
                    code: "thin_wall".to_owned(),
                    severity: "warning".to_owned(),
                    message: format!(
                        "body `{id}` minimum wall {:.4} is below threshold {:.4}",
                        wall.thickness, min_wall_limit
                    ),
                    bodies: vec![id.to_owned()],
                    value: Some(wall.thickness),
                });
            }
            Ok(_) => {}
            Err(err) => {
                findings.push(LintFinding {
                    code: "wall_check_unsupported".to_owned(),
                    severity: "warning".to_owned(),
                    message: format!(
                        "body `{id}` wall thickness could not be measured for min_wall check: {err}"
                    ),
                    bodies: vec![id.to_owned()],
                    value: None,
                });
            }
        }
    }
}

#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub(crate) fn evaluate_connectivity_fast(
    session: &Session,
) -> Result<cadio_kernel::contact::ConnectivitySummary, String> {
    let tolerance = cadio_model::Tolerance::default();
    let placed = session.visible_placements()?;
    let placed_bodies: Vec<(String, Cow<'_, cadio_model::Body>)> = placed
        .iter()
        .map(|pb| (pb.feature.id.clone(), pb.placement.apply_body(pb.body)))
        .collect();
    let refs: Vec<(String, &cadio_model::Body)> = placed_bodies
        .iter()
        .map(|(id, body)| (id.clone(), body.as_ref()))
        .collect();
    let fit_edges = session_fit_edges(session, &placed)?;
    let mate_edges = session_mate_edges(session);
    let default_contact_tol = cadio_kernel::contact::ContactTolerances::default().contact_tol;
    Ok(
        cadio_kernel::contact::assembly_connectivity_fast_with_mates(
            &refs,
            &fit_edges,
            &mate_edges,
            tolerance,
            default_contact_tol,
        ),
    )
}

fn session_fit_edges(
    session: &Session,
    placed: &[crate::session::links::PlacedBody<'_>],
) -> Result<Vec<(String, String)>, String> {
    let mut edges = Vec::new();
    for feature in session.computed_features().iter().filter(|f| !f.suppressed) {
        let Some(recipe) = feature
            .recipe
            .as_ref()
            .filter(|r| r.command == cadio_model::commands::FIT)
        else {
            continue;
        };
        let fit: cadio_model::commands::FitParams =
            serde_json::from_value(recipe.params.clone()).map_err(|error| error.to_string())?;
        let left = session.resolve_fit_targets(placed, &fit.a);
        let right = session.resolve_fit_targets(placed, &fit.b);
        for first in &left {
            for second in &right {
                if first.feature.id != second.feature.id {
                    edges.push((first.feature.id.clone(), second.feature.id.clone()));
                }
            }
        }
    }
    Ok(edges)
}

fn session_mate_edges(session: &Session) -> Vec<(String, String)> {
    session
        .mates()
        .iter()
        .filter(|mate| mate.parent.entity != mate.child.entity)
        .map(|mate| (mate.parent.entity.clone(), mate.child.entity.clone()))
        .collect()
}

pub(super) fn lint_session(
    session: &Session,
    params: &LintParams,
) -> Result<LintResult, CommandError> {
    if let Some(mw) = params.min_wall
        && (!mw.is_finite() || mw <= 0.0)
    {
        return Err(CommandError::InvalidParams(
            "`min_wall` must be a positive finite number".to_owned(),
        ));
    }
    let mut contact_tols = cadio_kernel::contact::ContactTolerances::default();
    if let Some(ct) = params.contact_tol {
        if !ct.is_finite() || ct < 0.0 {
            return Err(CommandError::InvalidParams(
                "`contact_tol` must be a non-negative finite number".to_owned(),
            ));
        }
        contact_tols.contact_tol = ct;
    }
    if let Some(nt) = params.near_tol {
        if !nt.is_finite() || nt < contact_tols.contact_tol {
            return Err(CommandError::InvalidParams(
                "`near_tol` must be finite and >= `contact_tol`".to_owned(),
            ));
        }
        contact_tols.near_tol = nt;
    } else if contact_tols.near_tol < contact_tols.contact_tol {
        // When `contact_tol` exceeds the default `near_tol` and `near_tol` was omitted,
        // raise the effective `near_tol` so broad-phase pruning stays consistent.
        contact_tols.near_tol = contact_tols.contact_tol;
    }
    let effective_near_tol = contact_tols.near_tol;
    if let Some(conn_tol) = params.connectivity_tol {
        if !conn_tol.is_finite() || conn_tol < 0.0 {
            return Err(CommandError::InvalidParams(
                "`connectivity_tol` must be a non-negative finite number".to_owned(),
            ));
        }
        if contact_tols.near_tol < conn_tol {
            contact_tols.near_tol = conn_tol;
        }
    }

    let dfm = super::observe_dfm::parse_dfm_params(params)?;
    let tolerance = cadio_model::Tolerance::default();
    let placed = session
        .visible_placements()
        .map_err(CommandError::Refused)?;
    let placed_bodies: Vec<(String, Cow<'_, cadio_model::Body>)> = placed
        .iter()
        .map(|pb| (pb.feature.id.clone(), pb.placement.apply_body(pb.body)))
        .collect();

    let mut findings = Vec::new();
    #[cfg(not(target_arch = "wasm32"))]
    let validate_workers = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(placed_bodies.len());
    #[cfg(target_arch = "wasm32")]
    let validate_workers = 1usize;
    if validate_workers <= 1 {
        for (id, body) in &placed_bodies {
            lint_body_checks(id, body.as_ref(), params.min_wall, tolerance, &mut findings);
            super::observe_dfm::lint_body_dfm(id, body.as_ref(), &dfm, tolerance, &mut findings);
        }
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        {
            let cursor = std::sync::atomic::AtomicUsize::new(0);
            let cursor_ref = &cursor;
            let bodies_ref = &placed_bodies;
            let min_wall = params.min_wall;
            let dfm_ref = &dfm;
            let mut per_body = Vec::new();
            std::thread::scope(|s| {
                let mut handles = Vec::with_capacity(validate_workers);
                for _ in 0..validate_workers {
                    handles.push(s.spawn(move || {
                        let mut local = Vec::new();
                        loop {
                            let idx = cursor_ref.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            if idx >= bodies_ref.len() {
                                break;
                            }
                            let (id, body) = &bodies_ref[idx];
                            let mut body_findings = Vec::new();
                            lint_body_checks(
                                id,
                                body.as_ref(),
                                min_wall,
                                tolerance,
                                &mut body_findings,
                            );
                            super::observe_dfm::lint_body_dfm(
                                id,
                                body.as_ref(),
                                dfm_ref,
                                tolerance,
                                &mut body_findings,
                            );
                            if !body_findings.is_empty() {
                                local.push((idx, body_findings));
                            }
                        }
                        local
                    }));
                }
                for handle in handles {
                    if let Ok(local) = handle.join() {
                        per_body.extend(local);
                    }
                }
            });
            per_body.sort_unstable_by_key(|(idx, _)| *idx);
            for (_, body_findings) in per_body {
                findings.extend(body_findings);
            }
        }
    }

    super::observe_dfm::lint_session_dfm(
        session,
        &placed,
        &placed_bodies,
        params,
        &dfm,
        tolerance,
        &mut findings,
    );

    let refs: Vec<(String, &cadio_model::Body)> = placed_bodies
        .iter()
        .map(|(id, body)| (id.clone(), body.as_ref()))
        .collect();
    let id_to_index: std::collections::BTreeMap<&str, usize> = refs
        .iter()
        .enumerate()
        .map(|(idx, (id, _))| (id.as_str(), idx))
        .collect();

    let unit = session.unit().as_str();
    let mut fits = std::collections::BTreeMap::new();
    let mut required_pairs = Vec::new();
    for feature in session.computed_features().iter().filter(|f| !f.suppressed) {
        let Some(recipe) = feature
            .recipe
            .as_ref()
            .filter(|r| r.command == cadio_model::commands::FIT)
        else {
            continue;
        };
        let fit: cadio_model::commands::FitParams =
            serde_json::from_value(recipe.params.clone())
                .map_err(|error| CommandError::Refused(error.to_string()))?;
        let [left, right] = [&fit.a, &fit.b].map(|name| {
            let targets = session.resolve_fit_targets(&placed, name);
            if targets.is_empty() {
                // Leave unmatched declarations in the index for fit_unverified.
                vec![name]
            } else {
                targets.into_iter().map(|p| &p.feature.id).collect()
            }
        });
        for first in left {
            for &second in &right {
                if let (Some(&i), Some(&j)) = (
                    id_to_index.get(first.as_str()),
                    id_to_index.get(second.as_str()),
                ) && i != j
                {
                    required_pairs.push((i.min(j), i.max(j)));
                }
                let mut pair = [first.clone(), second.clone()];
                pair.sort();
                fits.entry(pair)
                    .or_insert_with(Vec::new)
                    .push((fit.declared, fit.tolerance));
            }
        }
    }

    let include_disjoint = refs.len() <= 32 || params.include_contacts == Some(true);
    let graph = cadio_kernel::contact::assembly_contact_graph_filtered(
        &refs,
        &required_pairs,
        include_disjoint,
        tolerance,
        contact_tols,
    );

    let body_ids: Vec<String> = refs.iter().map(|(id, _)| id.clone()).collect();
    let fit_edges = session_fit_edges(session, &placed).map_err(CommandError::Refused)?;
    let mate_edges = session_mate_edges(session);
    let connectivity = cadio_kernel::contact::assembly_connectivity_with_mates(
        &body_ids,
        &graph,
        &fit_edges,
        &mate_edges,
        params.connectivity_tol,
    );

    use cadio_kernel::contact::ContactState;
    let mut contact_edges = Vec::with_capacity(graph.pairs.len());
    for mut edge in graph.pairs {
        let pair = [edge.a.clone(), edge.b.clone()];
        let declared = fits.remove(&pair).unwrap_or_default();
        // Broad-phase separation is sufficient for collision checks. A specified
        // clearance needs the actual distance even beyond the near-gap range.
        if !declared.is_empty() && edge.state == ContactState::Disjoint && edge.gap_is_lower_bound {
            let body = |id: &str| refs.iter().find(|(name, _)| name == id).map(|(_, b)| *b);
            let gap = body(&edge.a)
                .zip(body(&edge.b))
                .and_then(|(a, b)| cadio_kernel::gap::bodies_gap(a, b, tolerance).ok());
            if let Some(gap) = gap {
                edge.gap = gap.distance;
                edge.gap_is_lower_bound = false;
            } else {
                edge.state = ContactState::Unverified;
            }
        }
        let state_str = match edge.state {
            ContactState::Unverified => {
                let check = if edge.gap_is_lower_bound {
                    "surface distance"
                } else {
                    "interference"
                };
                findings.push(LintFinding {
                    code: "contact_unverified".to_owned(),
                    severity: "error".to_owned(),
                    message: format!(
                        "cannot verify {check} between `{}` and `{}`",
                        edge.a, edge.b
                    ),
                    bodies: pair.to_vec(),
                    value: None,
                });
                "UNVERIFIED"
            }
            ContactState::Intersecting => {
                findings.push(LintFinding {
                    code: "intersecting".to_owned(),
                    severity: "error".to_owned(),
                    message: format!(
                        "bodies `{}` and `{}` intersect ({}overlap volume {:.4} {unit}³)",
                        edge.a,
                        edge.b,
                        if edge.overlap_approximate {
                            "estimated "
                        } else {
                            ""
                        },
                        edge.overlap_volume.unwrap_or(0.0)
                    ),
                    bodies: vec![edge.a.clone(), edge.b.clone()],
                    value: edge.overlap_volume,
                });
                "INTERSECTING"
            }
            ContactState::Contact => "CONTACT",
            ContactState::NearGap if edge.gap > effective_near_tol => "DISJOINT",
            ContactState::NearGap if !declared.is_empty() => "NEAR_GAP",
            ContactState::NearGap => {
                findings.push(LintFinding {
                    code: "near_gap".to_owned(),
                    severity: "warning".to_owned(),
                    message: format!(
                        "bodies `{}` and `{}` have a near-gap of {:.4} {unit}",
                        edge.a, edge.b, edge.gap
                    ),
                    bodies: vec![edge.a.clone(), edge.b.clone()],
                    value: Some(edge.gap),
                });
                "NEAR_GAP"
            }
            ContactState::Disjoint => "DISJOINT",
        };
        if !matches!(
            edge.state,
            ContactState::Unverified | ContactState::Intersecting
        ) {
            for (required, allowed) in declared {
                if (required - edge.gap).abs() > allowed + tolerance.linear() {
                    findings.push(LintFinding {
                        code: "fit_mismatch".to_owned(),
                        severity: "error".to_owned(),
                        message: format!(
                            "fit `{}` to `{}` needs {} ± {} {unit} but measures {} {unit}",
                            edge.a, edge.b, required, allowed, edge.gap
                        ),
                        bodies: pair.to_vec(),
                        value: Some(edge.gap),
                    });
                }
            }
        }
        contact_edges.push(ContactEdgeInfo {
            a: edge.a,
            b: edge.b,
            state: state_str.to_owned(),
            gap: edge.gap,
            gap_is_lower_bound: edge.gap_is_lower_bound,
            overlap_volume: edge.overlap_volume,
            overlap_depth: edge.overlap_depth,
            overlap_approximate: edge.overlap_approximate,
            overlap_resolution: edge.overlap_resolution,
        });
    }

    for ([a, b], _) in fits {
        findings.push(LintFinding {
            code: "fit_unverified".to_owned(),
            severity: "error".to_owned(),
            message: format!("fit `{a}` to `{b}` has no pair of visible placed bodies to measure"),
            bodies: vec![a, b],
            value: None,
        });
    }
    if params.check_connectivity == Some(true) {
        if connectivity.component_count > 1 {
            for id in &connectivity.floating_bodies {
                findings.push(LintFinding {
                    code: "floating_body".to_owned(),
                    severity: "error".to_owned(),
                    message: format!(
                        "body `{id}` is floating (not physically touching or fitted to any other body)"
                    ),
                    bodies: vec![id.clone()],
                    value: None,
                });
            }
            for comp in connectivity
                .components
                .iter()
                .skip(1)
                .filter(|c| c.len() > 1)
            {
                findings.push(LintFinding {
                    code: "disconnected_component".to_owned(),
                    severity: "error".to_owned(),
                    message: format!(
                        "disconnected sub-assembly of {} bodies ({}) is not physically connected to the main assembly",
                        comp.len(),
                        comp.join(", ")
                    ),
                    bodies: comp.clone(),
                    value: Some(comp.len() as f64),
                });
            }
        }
        for [a, b] in &connectivity.mated_with_air_gap {
            findings.push(LintFinding {
                code: "mated_with_air_gap".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "mated bodies `{a}` and `{b}` have a physical air gap exceeding contact tolerance"
                ),
                bodies: vec![a.clone(), b.clone()],
                value: None,
            });
        }
        for [a, b] in &connectivity.mated_unverified {
            findings.push(LintFinding {
                code: "mated_unverified".to_owned(),
                severity: "error".to_owned(),
                message: format!(
                    "cannot verify physical contact between mated bodies `{a}` and `{b}`"
                ),
                bodies: vec![a.clone(), b.clone()],
                value: None,
            });
        }
    }
    let clean = findings.is_empty();
    let include_contacts = !clean || params.include_contacts == Some(true);
    let include_connectivity =
        !clean || params.check_connectivity == Some(true) || params.include_contacts == Some(true);
    Ok(LintResult {
        clean,
        findings,
        contacts: if include_contacts {
            contact_edges
        } else {
            Vec::new()
        },
        component_count: include_connectivity.then_some(connectivity.component_count),
        touching_body_count: include_connectivity.then_some(connectivity.touching_body_count),
        floating_bodies: if include_connectivity {
            connectivity.floating_bodies
        } else {
            Vec::new()
        },
        components: if include_connectivity {
            connectivity.components
        } else {
            Vec::new()
        },
        mated_with_air_gap: if include_connectivity {
            connectivity.mated_with_air_gap
        } else {
            Vec::new()
        },
        mated_unverified: if include_connectivity {
            connectivity.mated_unverified
        } else {
            Vec::new()
        },
    })
}

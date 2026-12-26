//! 100% contract matrix across every registered command in `system.commands`:
//! - validates metadata and closed JSON parameter/result schemas for every command,
//! - executes valid invocations in seeded states and checks undo contracts,
//! - executes invalid/refusal invocations and asserts zero partial mutation.

mod seed;
mod specs_modeling;
mod specs_sketch_ui;
mod specs_system_io;
mod specs_verticals;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use cadio_app::agent::{AgentCore, Request, Response};
use cadio_app::session::{HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin};
use serde_json::{Value, json};

use self::seed::{
    sample_dxf, sample_svg, seed_session, write_fast_design_project, write_leaf_document,
    write_unsewn_six_face_step,
};
use super::TempDirGuard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SeedKind {
    Empty,
    ExtrudedBox,
    HoledBox,
    ProfileBox,
    TwoBoxesStaggered,
    TwoBoxesThrough,
    BoxAndCylinder,
    TwoProfilesLoft,
    PendingBody,
    SelectedBox,
    WithAgentJournal,
    WithParamsAndConfigs,
    WithRustDsl,
    TwoOccurrencesUnmated,
    WithAssemblyMates,
    WithOpenStep,
    WithSavedDoc,
    WithLinkedComponent,
    WithDrawingSheet,
    WithDesignProject,
    WithUiHandles,
    WithRecoveredAutosave,
    WithCustomFeature,
    WithSheetMetal,
    WithSketch3D,
    WithSubdSolid,
    WithCamToolpath,
}

/// Undo semantics for a command: `DocUndo` (`doc.undo`), `DesignUndo` (`design.undo`), `ReadOnly`,
/// `NaUiOrStaging`, `FileIoOrLifecycle`, `HistoryNav`, or `ChannelOrDispatch`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UndoContract {
    DocUndo,
    DesignUndo,
    ReadOnly,
    NaUiOrStaging,
    FileIoOrLifecycle,
    HistoryNav,
    ChannelOrDispatch,
}

#[derive(Clone)]
pub(super) struct ContractSpec {
    pub(super) id: &'static str,
    pub(super) seed: SeedKind,
    pub(super) undo: UndoContract,
    pub(super) valid_params: fn(&SeedContext) -> Value,
    pub(super) invalid_params: fn(&SeedContext) -> Value,
    pub(super) expect_result_keys: &'static [&'static str],
    pub(super) result_check: Option<fn(&Value) -> bool>,
    pub(super) needs_allow_paths: bool,
}

pub(super) struct SeedContext {
    tmp: TempDirGuard,
    saved_doc: PathBuf,
    patched_doc: PathBuf,
    review: Value,
    autosave_file: PathBuf,
    step_solid: PathBuf,
    step_assembly: PathBuf,
    step_open_shell: PathBuf,
    dxf_file: PathBuf,
    svg_file: PathBuf,
    subassembly_file: PathBuf,
    linked_leaf: PathBuf,
    late_leaf: PathBuf,
    changed_leaf: PathBuf,
    design_dir: PathBuf,
    design_lib: PathBuf,
    body_id: String,
    second_id: String,
    mate_id: String,
    top_face_id: u64,
    neg_y_face_id: u64,
    pos_y_face_id: u64,
    pos_x_face_id: u64,
    hole_cyl_face_id: u64,
    edge_id: u64,
}

impl SeedContext {
    fn new() -> Self {
        let tmp = TempDirGuard::new("matrix");
        let step_solid = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exchange/trimmed-bspline-cap.step");
        let step_assembly = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/exchange/assembly-two-plates.step");
        let step_open_shell = tmp.path("open_shell.step");
        write_unsewn_six_face_step(&step_open_shell);

        let dxf_file = tmp.path("rect.dxf");
        std::fs::write(&dxf_file, sample_dxf()).expect("write sample dxf");
        let svg_file = tmp.path("rect.svg");
        std::fs::write(&svg_file, sample_svg()).expect("write sample svg");

        let subassembly_file = tmp.path("sub.cadio");
        let linked_leaf = tmp.path("leaf.cadio");
        let late_leaf = tmp.path("late.cadio");
        let changed_leaf = tmp.path("changed_leaf.cadio");
        let saved_doc = tmp.path("saved.cadio");
        let patched_doc = tmp.path("patched.cadio");
        let autosave_file = tmp.path("autosave.cadio");

        // A part another document links, and the same part after an edit: a reload is the change
        // between them, so both are written before the matrix runs.
        write_leaf_document(&linked_leaf, 12.0);
        write_leaf_document(&late_leaf, 12.0);
        write_leaf_document(&changed_leaf, 18.0);

        let design_dir = tmp.path("design_proj");
        let design_lib = design_dir.join("src/lib.rs");
        write_fast_design_project(&design_dir);

        Self {
            tmp,
            saved_doc,
            patched_doc,
            review: Value::Null,
            autosave_file,
            step_solid,
            step_assembly,
            step_open_shell,
            dxf_file,
            svg_file,
            subassembly_file,
            linked_leaf,
            late_leaf,
            changed_leaf,
            design_dir,
            design_lib,
            body_id: "f1".to_owned(),
            second_id: "f2".to_owned(),
            mate_id: "m1".to_owned(),
            top_face_id: 0,
            neg_y_face_id: 0,
            pos_y_face_id: 0,
            pos_x_face_id: 0,
            hole_cyl_face_id: 0,
            edge_id: 0,
        }
    }

    fn allow_paths(&self) -> Vec<PathBuf> {
        let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
        vec![self.tmp.0.clone(), fixtures]
    }
}

#[derive(Clone, Debug, PartialEq)]
struct SessionSnapshot {
    revision: u64,
    undo_depth: usize,
    redo_depth: usize,
    dirty: bool,
    feature_ids: Vec<String>,
    feature_names: Vec<String>,
    feature_suppressed: Vec<bool>,
    feature_hidden: Vec<bool>,
    feature_volumes: Vec<Option<f64>>,
    program_len: usize,
    parameters: BTreeMap<String, String>,
    bindings: BTreeMap<String, String>,
    configurations: BTreeMap<String, cadio_model::Configuration>,
    active_configuration: Option<String>,
    mate_ids: Vec<String>,
    title_block: String,
    pending_cmd: Option<String>,
}

impl SessionSnapshot {
    fn capture(session: &Session) -> Self {
        Self {
            revision: session.revision(),
            undo_depth: session.undo_depth(),
            redo_depth: session.redo_depth(),
            dirty: session.is_dirty(),
            feature_ids: session.features().iter().map(|f| f.id.clone()).collect(),
            feature_names: session.features().iter().map(|f| f.name.clone()).collect(),
            feature_suppressed: session.features().iter().map(|f| f.suppressed).collect(),
            feature_hidden: session.features().iter().map(|f| f.hidden).collect(),
            feature_volumes: session.features().iter().map(|f| f.volume()).collect(),
            program_len: session.program().len(),
            parameters: session.parameters().clone(),
            bindings: session.bindings().clone(),
            configurations: session.configurations().clone(),
            active_configuration: session.active_configuration().map(str::to_owned),
            mate_ids: session.mates().iter().map(|m| m.id.clone()).collect(),
            title_block: format!(
                "{}|{}|{}|{}",
                session.title_block().title,
                session.title_block().part_number,
                session.title_block().author,
                session.title_block().revision
            ),
            pending_cmd: session.pending().map(|p| p.label().to_owned()),
        }
    }

    fn check_doc_restored(&self, other: &Self, id: &str) -> Result<(), String> {
        if self.feature_ids != other.feature_ids {
            return Err(format!(
                "`{id}` undo feature_ids mismatch: {:?} vs {:?}",
                self.feature_ids, other.feature_ids
            ));
        }
        if self.feature_names != other.feature_names {
            return Err(format!(
                "`{id}` undo feature_names mismatch: {:?} vs {:?}",
                self.feature_names, other.feature_names
            ));
        }
        if self.feature_suppressed != other.feature_suppressed {
            return Err(format!(
                "`{id}` undo suppressed mismatch: {:?} vs {:?}",
                self.feature_suppressed, other.feature_suppressed
            ));
        }
        if self.feature_hidden != other.feature_hidden {
            return Err(format!(
                "`{id}` undo hidden mismatch: {:?} vs {:?}",
                self.feature_hidden, other.feature_hidden
            ));
        }
        if self.feature_volumes.len() != other.feature_volumes.len() {
            return Err(format!(
                "`{id}` undo feature count mismatch: {} vs {}",
                self.feature_volumes.len(),
                other.feature_volumes.len()
            ));
        }
        for (idx, (a, b)) in self
            .feature_volumes
            .iter()
            .zip(other.feature_volumes.iter())
            .enumerate()
        {
            match (a, b) {
                (Some(va), Some(vb)) => {
                    if (va - vb).abs() >= 1e-4 {
                        return Err(format!("`{id}` undo volume[{idx}] mismatch: {va} vs {vb}"));
                    }
                }
                (None, None) => {}
                _ => {
                    return Err(format!(
                        "`{id}` undo volume presence[{idx}] mismatch: {a:?} vs {b:?}"
                    ));
                }
            }
        }
        if self.program_len != other.program_len {
            return Err(format!(
                "`{id}` undo program_len mismatch: {} vs {}",
                self.program_len, other.program_len
            ));
        }
        if self.parameters != other.parameters {
            return Err(format!(
                "`{id}` undo parameters mismatch: {:?} vs {:?}",
                self.parameters, other.parameters
            ));
        }
        if self.bindings != other.bindings {
            return Err(format!(
                "`{id}` undo bindings mismatch: {:?} vs {:?}",
                self.bindings, other.bindings
            ));
        }
        if self.configurations != other.configurations {
            return Err(format!(
                "`{id}` undo configurations mismatch: {:?} vs {:?}",
                self.configurations, other.configurations
            ));
        }
        if self.active_configuration != other.active_configuration {
            return Err(format!(
                "`{id}` undo active_configuration mismatch: {:?} vs {:?}",
                self.active_configuration, other.active_configuration
            ));
        }
        if self.mate_ids != other.mate_ids {
            return Err(format!(
                "`{id}` undo mate_ids mismatch: {:?} vs {:?}",
                self.mate_ids, other.mate_ids
            ));
        }
        if self.title_block != other.title_block {
            return Err(format!(
                "`{id}` undo title_block mismatch: {:?} vs {:?}",
                self.title_block, other.title_block
            ));
        }
        Ok(())
    }
}

fn call_core(
    core: &mut AgentCore,
    session: &mut Session,
    registry: &Registry,
    ui: &UiSnapshot,
    id: &str,
    params: Value,
    allow_paths: Vec<PathBuf>,
) -> Response {
    core.answer(
        session,
        registry,
        ui.clone(),
        Request {
            id: id.to_owned(),
            params,
            token: String::new(),
            if_revision: None,
            allow_paths,
        },
    )
}

fn ui_for_session(
    core: &AgentCore,
    session: &Session,
    extra_handles: Vec<HandleInfo>,
) -> UiSnapshot {
    let agent = core.state().lock().map(|s| s.clone()).unwrap_or_default();
    UiSnapshot {
        agent,
        capture: Some(cadio_app::gpu::capture),
        grid: session.view().grid(),
        display: session.view().display(),
        handles: extra_handles,
        viewport: Some([0.0, 0.0, 640.0, 480.0]),
        ..UiSnapshot::default()
    }
}

fn empty(_: &SeedContext) -> Value {
    json!({})
}

fn bogus(_: &SeedContext) -> Value {
    json!({ "__bogus_unknown_param__": 123 })
}

/// A planar degree (1, 1) patch over a 10 mm square, as the command schema states it.
fn flat_patch_spec() -> Value {
    json!({
        "degree_u": 1,
        "degree_v": 1,
        "control": [
            [[0.0, 0.0, 0.0], [0.0, 10.0, 0.0]],
            [[10.0, 0.0, 0.0], [10.0, 10.0, 0.0]],
        ],
        "weights": [[1.0, 1.0], [1.0, 1.0]],
        "knots_u": [0.0, 0.0, 1.0, 1.0],
        "knots_v": [0.0, 0.0, 1.0, 1.0],
    })
}

fn line_curve_spec(from: [f64; 3], to: [f64; 3]) -> Value {
    json!({ "degree": 1, "control": [from, to], "weights": [1.0, 1.0], "knots": [0.0, 0.0, 1.0, 1.0] })
}

fn contract_matrix() -> Vec<ContractSpec> {
    let mut specs = specs_system_io::specs();
    specs.extend(specs_modeling::specs());
    specs.extend(specs_sketch_ui::specs());
    specs.extend(specs_verticals::specs());
    specs.extend(super::custom_feature_contracts::specs());
    specs.extend(super::sdk_bridge_contracts::specs());
    specs
}

fn validate_schema_and_metadata(cmd: &Value) {
    let id = cmd["id"].as_str().expect("command id string");
    assert!(!id.is_empty() && id.contains('.'), "bad command id `{id}`");

    let label = cmd["label"].as_str().expect("label string");
    assert!(!label.trim().is_empty(), "`{id}` has empty label");

    let short = cmd["short"].as_str().expect("short string");
    assert!(!short.trim().is_empty(), "`{id}` has empty short label");

    let group = cmd["group"].as_str().expect("group string");
    assert!(
        matches!(
            group,
            "Document" | "Modify" | "Orient" | "Display" | "View" | "System" | "Observe"
        ),
        "`{id}` has unexpected group `{group}`"
    );

    let params = &cmd["params"];
    assert_eq!(
        params.get("type").and_then(Value::as_str),
        Some("object"),
        "`{id}` params schema must be object: {params}"
    );
    assert_eq!(
        params.get("additionalProperties").and_then(Value::as_bool),
        Some(false),
        "`{id}` params schema must be closed (additionalProperties: false): {params}"
    );

    if let Some(required) = params.get("required").and_then(Value::as_array) {
        let props = params
            .get("properties")
            .and_then(Value::as_object)
            .unwrap_or_else(|| panic!("`{id}` has required fields without properties"));
        for req in required {
            let key = req.as_str().expect("required key string");
            assert!(
                props.contains_key(key),
                "`{id}` required key `{key}` missing from properties: {params}"
            );
        }
    }

    assert!(
        cmd["result"].is_object() && !cmd["result"].as_object().unwrap().is_empty(),
        "`{id}` must declare non-empty result schema"
    );
}

#[test]
fn command_contract_matrix_covers_100_percent_of_live_registry() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut probe_core = AgentCore::new();
    let mut probe_session = Session::new();
    let probe_ui = ui_for_session(&probe_core, &probe_session, Vec::new());

    let listed = call_core(
        &mut probe_core,
        &mut probe_session,
        &registry,
        &probe_ui,
        "system.commands",
        json!({}),
        Vec::new(),
    );
    assert!(listed.ok, "system.commands failed: {listed:?}");
    let live_commands = listed.result.unwrap()["commands"]
        .as_array()
        .expect("commands array")
        .clone();

    let live_ids: BTreeSet<String> = live_commands
        .iter()
        .map(|c| c["id"].as_str().unwrap().to_owned())
        .collect();
    let table_ids: BTreeSet<String> = registry
        .commands()
        .iter()
        .map(|c| c.id.to_owned())
        .collect();
    assert_eq!(
        live_ids, table_ids,
        "system.commands must match Registry::commands() 1-to-1"
    );

    let matrix = contract_matrix();
    let mut matrix_map: BTreeMap<&'static str, ContractSpec> = BTreeMap::new();
    for spec in matrix {
        assert!(
            matrix_map.insert(spec.id, spec.clone()).is_none(),
            "duplicate contract matrix entry for `{}`",
            spec.id
        );
    }

    let matrix_ids: BTreeSet<String> = matrix_map.keys().map(|s| (*s).to_owned()).collect();
    let missing: Vec<&String> = live_ids.difference(&matrix_ids).collect();
    let stale: Vec<&String> = matrix_ids.difference(&live_ids).collect();
    assert!(
        missing.is_empty() && stale.is_empty(),
        "contract matrix drift! missing={missing:?}, stale={stale:?} (live={}, matrix={})",
        live_ids.len(),
        matrix_ids.len()
    );

    let mut ctx = SeedContext::new();
    let allow_all = ctx.allow_paths();
    let mut failures: Vec<String> = Vec::new();

    for cmd in &live_commands {
        validate_schema_and_metadata(cmd);
        let id = cmd["id"].as_str().unwrap();
        let spec = &matrix_map[id];

        // 1. Invalid / refusal case — must return structured error and zero partial mutation.
        {
            let (mut session, mut core, handles) = seed_session(spec.seed, &mut ctx, &registry);
            let before = SessionSnapshot::capture(&session);
            let ui = ui_for_session(&core, &session, handles);
            let invalid_params = (spec.invalid_params)(&ctx);
            let allow = if spec.needs_allow_paths {
                allow_all.clone()
            } else {
                Vec::new()
            };
            let refused = call_core(
                &mut core,
                &mut session,
                &registry,
                &ui,
                id,
                invalid_params,
                allow,
            );
            if refused.ok {
                failures.push(format!(
                    "`{id}` invalid invocation unexpectedly succeeded: {refused:?}"
                ));
            } else {
                match refused.error.as_ref() {
                    None => failures.push(format!("`{id}` error missing payload: {refused:?}")),
                    Some(err) => {
                        if !err
                            .get("kind")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty())
                        {
                            failures.push(format!("`{id}` error missing kind: {refused:?}"));
                        }
                        if !err
                            .get("message")
                            .and_then(Value::as_str)
                            .is_some_and(|s| !s.is_empty())
                        {
                            failures.push(format!("`{id}` error missing message: {refused:?}"));
                        }
                    }
                }
            }
            let after = SessionSnapshot::capture(&session);
            if after != before {
                failures.push(format!(
                    "`{id}` caused partial mutation on refusal! before={before:?} after={after:?}"
                ));
            }
        }

        // 2. Valid invocation + result shape + Undo verification.
        {
            let (mut session, mut core, handles) = seed_session(spec.seed, &mut ctx, &registry);
            let valid_params = if id == "doc.set_feature" {
                let ui = ui_for_session(&core, &session, handles.clone());
                let added = call_core(
                    &mut core,
                    &mut session,
                    &registry,
                    &ui,
                    "doc.fixture_add_body",
                    json!({}),
                    Vec::new(),
                );
                assert!(added.ok);
                json!({ "id": "f1", "size": 3.5 })
            } else if id == "doc.redo" {
                let ui = ui_for_session(&core, &session, handles.clone());
                let undone = call_core(
                    &mut core,
                    &mut session,
                    &registry,
                    &ui,
                    "doc.undo",
                    json!({}),
                    Vec::new(),
                );
                assert!(undone.ok);
                json!({})
            } else if id == "design.undo" {
                let ui = ui_for_session(&core, &session, handles.clone());
                let edit_params = (matrix_map["design.edit"].valid_params)(&ctx);
                let edited = call_core(
                    &mut core,
                    &mut session,
                    &registry,
                    &ui,
                    "design.edit",
                    edit_params,
                    allow_all.clone(),
                );
                assert!(edited.ok, "pre-step design.edit failed: {edited:?}");
                json!({})
            } else {
                (spec.valid_params)(&ctx)
            };

            let before = SessionSnapshot::capture(&session);
            let ui = ui_for_session(&core, &session, handles.clone());
            let allow = if spec.needs_allow_paths {
                allow_all.clone()
            } else {
                Vec::new()
            };
            let resp = call_core(
                &mut core,
                &mut session,
                &registry,
                &ui,
                id,
                valid_params,
                allow,
            );
            if !resp.ok {
                failures.push(format!("`{id}` valid invocation failed: {resp:?}"));
                continue;
            }
            let Some(result) = resp.result.as_ref() else {
                failures.push(format!("`{id}` ok=true but missing result payload"));
                continue;
            };

            for key in spec.expect_result_keys {
                if result.get(*key).is_none() {
                    failures.push(format!(
                        "`{id}` result missing expected key `{key}`: {result}"
                    ));
                }
            }
            if let Some(check) = spec.result_check
                && !check(result)
            {
                failures.push(format!(
                    "`{id}` result failed shape/value predicate: {result}"
                ));
            }

            let after = SessionSnapshot::capture(&session);
            match spec.undo {
                UndoContract::ReadOnly => {
                    if after != before {
                        failures.push(format!(
                            "read-only `{id}` mutated session state! before={before:?} after={after:?}"
                        ));
                    }
                }
                UndoContract::DocUndo => {
                    if after.undo_depth <= before.undo_depth {
                        failures.push(format!(
                            "`{id}` did not push a document undo step (before={}, after={})",
                            before.undo_depth, after.undo_depth
                        ));
                        continue;
                    }
                    let ui_undo = ui_for_session(&core, &session, handles);
                    let undo_resp = call_core(
                        &mut core,
                        &mut session,
                        &registry,
                        &ui_undo,
                        "doc.undo",
                        json!({}),
                        Vec::new(),
                    );
                    if !undo_resp.ok {
                        failures.push(format!("`{id}` doc.undo failed: {undo_resp:?}"));
                        continue;
                    }
                    if undo_resp.result.as_ref().unwrap()["changed"] != json!(true) {
                        failures.push(format!(
                            "`{id}` doc.undo reported changed!=true: {:?}",
                            undo_resp.result
                        ));
                    }
                    let restored = SessionSnapshot::capture(&session);
                    if restored.undo_depth != before.undo_depth {
                        failures.push(format!(
                            "`{id}` doc.undo did not restore undo_depth (before={}, restored={})",
                            before.undo_depth, restored.undo_depth
                        ));
                    }
                    if let Err(diff) = before.check_doc_restored(&restored, id) {
                        failures.push(diff);
                    }
                }
                UndoContract::DesignUndo => {
                    if !session.has_design_undo() {
                        failures.push(format!("`{id}` did not push a design undo entry"));
                        continue;
                    }
                    let ui_undo = ui_for_session(&core, &session, handles);
                    let undo_resp = call_core(
                        &mut core,
                        &mut session,
                        &registry,
                        &ui_undo,
                        "design.undo",
                        json!({}),
                        allow_all.clone(),
                    );
                    if !undo_resp.ok {
                        failures.push(format!("`{id}` design.undo failed: {undo_resp:?}"));
                    }
                }
                UndoContract::NaUiOrStaging => {
                    if after.undo_depth != before.undo_depth {
                        failures.push(format!(
                            "`{id}` (UI/staging) pushed document undo steps (before={}, after={})",
                            before.undo_depth, after.undo_depth
                        ));
                    }
                }
                UndoContract::FileIoOrLifecycle
                | UndoContract::HistoryNav
                | UndoContract::ChannelOrDispatch => {}
            }
        }
    }

    assert!(
        failures.is_empty(),
        "command_contract_matrix had {} failure(s):\n{}",
        failures.len(),
        failures.join("\n")
    );
}

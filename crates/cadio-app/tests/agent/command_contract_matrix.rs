//! Systematic 100% contract matrix across every registered command in `system.commands`:
//! 1. Pulls the live command table via `system.commands` and fails if any command lacks a contract.
//! 2. Validates metadata and closed JSON parameter/result schemas for every command.
//! 3. Executes a valid invocation in an appropriate seeded state and asserts meaningful result shape.
//! 4. Verifies Undo behavior (doc.undo / design.undo restoration or explicit non-undoable class).
//! 5. Executes an invalid/refusal invocation and asserts structured error with zero partial mutation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use cadio_app::agent::{AgentCore, Request, Response};
use cadio_app::session::{HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_exchange::step_text;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance, Unit};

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UndoContract {
    /// Pushes a document undo frame; `doc.undo` restores prior document/feature/param state.
    DocUndo,
    /// Design source file edit; `design.undo` restores the source file and project.
    DesignUndo,
    /// Read-only inspection/query; leaves revision, undo_depth, features, and program unchanged.
    ReadOnly,
    /// UI/camera/selection/sketch/pending staging; does not push a document undo step.
    NaUiOrStaging,
    /// File I/O or full document lifecycle replacement (`doc.new`, `doc.open`, `doc.save`, `doc.export_*`, etc.).
    FileIoOrLifecycle,
    /// History/undo navigation command itself (`doc.undo`, `doc.redo`, `edit.undo`, `doc.rollback`, `ui.agent_undo`).
    HistoryNav,
    /// Channel control or dispatch wrapper (`agent.*`, `plan.run`, `system.press`, `ui.palette_run`).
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

fn seed_session(
    kind: SeedKind,
    ctx: &mut SeedContext,
    registry: &Registry,
) -> (Session, AgentCore, Vec<HandleInfo>) {
    let mut session = Session::new();
    let mut core = AgentCore::new();
    let mut handles = Vec::new();
    let allow = ctx.allow_paths();

    let mut run = |id: &str, params: Value| {
        let ui = ui_for_session(&core, &session, handles.clone());
        let resp = call_core(
            &mut core,
            &mut session,
            registry,
            &ui,
            id,
            params,
            allow.clone(),
        );
        assert!(resp.ok, "seed `{kind:?}` step `{id}` failed: {resp:?}");
        resp.result.unwrap_or(Value::Null)
    };

    match kind {
        SeedKind::Empty => {}
        SeedKind::ExtrudedBox => {
            let res = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            ctx.body_id = res["id"].as_str().unwrap_or("f1").to_owned();
            ctx.top_face_id = top_face_id(&session, &ctx.body_id);
            ctx.neg_y_face_id = face_id_by_normal(&session, &ctx.body_id, [0.0, -1.0, 0.0]);
            ctx.pos_y_face_id = face_id_by_normal(&session, &ctx.body_id, [0.0, 1.0, 0.0]);
            ctx.pos_x_face_id = face_id_by_normal(&session, &ctx.body_id, [1.0, 0.0, 0.0]);
            ctx.edge_id = first_edge_id(&session, &ctx.body_id);
        }
        SeedKind::HoledBox => {
            let b = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            );
            let bid = b["id"].as_str().unwrap().to_owned();
            let h = run("doc.cut_hole", json!({ "id": bid, "radius": 3.0 }));
            ctx.body_id = h["id"].as_str().unwrap().to_owned();
            ctx.hole_cyl_face_id = cylinder_face_id(&session, &ctx.body_id);
            ctx.top_face_id = top_face_id(&session, &ctx.body_id);
        }
        SeedKind::ProfileBox => {
            let res = run(
                "doc.create_profile",
                json!({
                    "points": [[0.0, 0.0], [20.0, 0.0], [20.0, 10.0], [0.0, 10.0]],
                    "below": 5.0,
                    "above": 5.0
                }),
            );
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
            ctx.top_face_id = top_face_id(&session, &ctx.body_id);
        }
        SeedKind::TwoBoxesStaggered => {
            let a = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            );
            let b = run(
                "doc.create_body",
                json!({ "width": 12.0, "height": 12.0, "below": 5.0, "above": 5.0 }),
            );
            let bid = b["id"].as_str().unwrap().to_owned();
            run(
                "doc.place",
                json!({ "id": bid, "x": 6.0, "y": 4.0, "z": 0.0 }),
            );
            ctx.body_id = a["id"].as_str().unwrap().to_owned();
            ctx.second_id = bid;
        }
        SeedKind::TwoBoxesThrough => {
            let a = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            );
            let b = run(
                "doc.create_body",
                json!({ "width": 6.0, "height": 6.0, "below": 8.0, "above": 8.0 }),
            );
            let bid = b["id"].as_str().unwrap().to_owned();
            run(
                "doc.place",
                json!({ "id": bid, "x": 0.0, "y": 0.0, "z": 0.0 }),
            );
            ctx.body_id = a["id"].as_str().unwrap().to_owned();
            ctx.second_id = bid;
        }
        SeedKind::BoxAndCylinder => {
            let a = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
            );
            let b = run(
                "doc.create_cylinder",
                json!({ "radius": 3.0, "height": 16.0 }),
            );
            let bid = b["id"].as_str().unwrap().to_owned();
            run(
                "doc.place",
                json!({ "id": bid, "x": 0.0, "y": 0.0, "z": 0.0 }),
            );
            ctx.body_id = a["id"].as_str().unwrap().to_owned();
            ctx.second_id = bid;
        }
        SeedKind::TwoProfilesLoft => {
            run(
                "doc.create_datum_plane",
                json!({ "name": "top_plane", "plane": "xy", "offset": 16.0 }),
            );
            let s1 = run(
                "doc.create_profile",
                json!({
                    "plane": "xy",
                    "points": [[0.0, 0.0], [16.0, 0.0], [16.0, 12.0], [0.0, 12.0]],
                    "below": 1.0,
                    "above": 1.0
                }),
            );
            let s2 = run(
                "doc.create_profile",
                json!({
                    "plane": "top_plane",
                    "points": [[3.0, 2.0], [13.0, 2.0], [13.0, 10.0], [3.0, 10.0]],
                    "below": 1.0,
                    "above": 1.0
                }),
            );
            ctx.body_id = s1["id"].as_str().unwrap().to_owned();
            ctx.second_id = s2["id"].as_str().unwrap().to_owned();
        }
        SeedKind::PendingBody => {
            run("doc.begin_body", json!({}));
        }
        SeedKind::SelectedBox => {
            let res = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
            run("select.entity", json!({ "entity": ctx.body_id }));
            run("select.face", json!({ "entity": ctx.body_id, "index": 0 }));
        }
        SeedKind::WithAgentJournal => {
            let res = run("doc.create_body", json!({}));
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
        }
        SeedKind::WithParamsAndConfigs => {
            let res = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
            run("doc.set_parameter", json!({ "name": "w", "expr": "25" }));
            run(
                "doc.set_parameter",
                json!({ "name": "unused_p", "expr": "5" }),
            );
            run(
                "doc.set_configuration",
                json!({ "name": "cfg1", "parameters": { "w": 32.0 }, "description": "wide" }),
            );
        }
        SeedKind::WithRustDsl => {
            let src = r#"
use cadio_design::{Part, body_command};
pub fn plate() -> Part {
    Part::new("plate").feature("box1", body_command(20.0, 10.0, 5.0, 5.0)).unwrap()
}
"#;
            run("doc.apply_rust_dsl", json!({ "source": src }));
        }
        SeedKind::TwoOccurrencesUnmated => {
            let def = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            let def_id = def["id"].as_str().unwrap().to_owned();
            run("doc.set_hidden", json!({ "id": def_id, "hidden": true }));
            let o1 = run(
                "doc.occurrence",
                json!({ "definition": def_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
            );
            let o2 = run(
                "doc.occurrence",
                json!({ "definition": def_id, "x": 30.0, "y": 0.0, "z": 0.0 }),
            );
            ctx.body_id = o1["id"].as_str().unwrap().to_owned();
            ctx.second_id = o2["id"].as_str().unwrap().to_owned();
        }
        SeedKind::WithAssemblyMates => {
            let def = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            let def_id = def["id"].as_str().unwrap().to_owned();
            run("doc.set_hidden", json!({ "id": def_id, "hidden": true }));
            let o1 = run(
                "doc.occurrence",
                json!({ "definition": def_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
            );
            let o2 = run(
                "doc.occurrence",
                json!({ "definition": def_id, "x": 30.0, "y": 0.0, "z": 0.0 }),
            );
            let o1_id = o1["id"].as_str().unwrap().to_owned();
            let o2_id = o2["id"].as_str().unwrap().to_owned();
            run(
                "doc.mate_from_picks",
                json!({
                    "id": "m1",
                    "parent_entity": o1_id,
                    "parent_face": 0,
                    "child_entity": o2_id,
                    "child_face": 1,
                    "kind": { "kind": "distance", "value": 5.0 }
                }),
            );
            ctx.body_id = o1_id;
            ctx.second_id = o2_id;
            ctx.mate_id = "m1".to_owned();
        }
        SeedKind::WithOpenStep => {
            let res = run(
                "doc.import_step",
                json!({ "path": ctx.step_open_shell.display().to_string() }),
            );
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
        }
        SeedKind::WithSavedDoc => {
            // Prepare reusable subassembly file too.
            let mut sub = Session::new();
            let mut sub_core = AgentCore::new();
            let ui = ui_for_session(&sub_core, &sub, Vec::new());
            call_core(
                &mut sub_core,
                &mut sub,
                registry,
                &ui,
                "doc.create_body",
                json!({ "width": 8.0, "height": 8.0, "below": 2.0, "above": 2.0 }),
                allow.clone(),
            );
            call_core(
                &mut sub_core,
                &mut sub,
                registry,
                &ui,
                "doc.save",
                json!({ "path": ctx.subassembly_file.display().to_string() }),
                allow.clone(),
            );

            run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            run("doc.save", json!({"path": ctx.saved_doc}));
            run("doc.set_params", json!({"id":"f1","params":{"width":30.0}}));
            run("doc.save", json!({"path": ctx.patched_doc}));
            run("doc.open", json!({"path": ctx.saved_doc}));
            ctx.review = run("doc.patch", json!({"path": ctx.patched_doc}));
        }
        SeedKind::WithLinkedComponent => {
            // A document saved beside the parts it links. One of them is edited on disk and not
            // yet reloaded, so `doc.reload_links` has a change to refresh and an undo step to
            // open; the other was already refreshed, which is what an unchanged link looks like.
            // Both parts are rewritten every time this seed runs: the matrix seeds the same state
            // more than once, and a reload has to have a change to find each time.
            write_leaf_document(&ctx.linked_leaf, 12.0);
            write_leaf_document(&ctx.late_leaf, 12.0);
            let root = ctx.tmp.path("linked_root.cadio");
            run("doc.save", json!({ "path": root.display().to_string() }));
            // The channel takes absolute paths; the link itself is recorded relative to the
            // document, because that is what makes a saved project portable.
            for (file, definition) in [(&ctx.linked_leaf, "leaf"), (&ctx.late_leaf, "late")] {
                let name = file
                    .file_name()
                    .expect("a file name")
                    .to_string_lossy()
                    .into_owned();
                let linked = run(
                    "doc.link_component",
                    json!({ "path": name, "definition": definition }),
                );
                assert_eq!(linked["definition"], json!(definition));
            }
            std::fs::copy(&ctx.changed_leaf, &ctx.linked_leaf).expect("edit the linked part");
            run("doc.reload_links", json!({ "definition": "leaf" }));
            std::fs::copy(&ctx.changed_leaf, &ctx.late_leaf).expect("edit the late part");
        }
        SeedKind::WithDrawingSheet => {
            let a = run(
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            );
            ctx.body_id = a["id"].as_str().unwrap().to_owned();
            // One sheet with a front view, so adding a view and measuring an edge both have a
            // sheet to be stated on — which is what makes those two commands testable at all.
            run(
                "doc.create_drawing_sheet",
                json!({ "name": "sheet1", "size": "a4" }),
            );
            run(
                "doc.add_drawing_view",
                json!({ "sheet": "sheet1", "view": "front", "kind": "orthographic", "direction": "front" }),
            );
            // Read after the seeding calls: the closure above holds the session mutably.
            ctx.edge_id = first_edge_id(&session, &ctx.body_id);
        }
        SeedKind::WithDesignProject => {
            write_fast_design_project(&ctx.design_dir);
            run(
                "design.open",
                json!({ "path": ctx.design_dir.display().to_string(), "trust_builder": true }),
            );
        }
        SeedKind::WithUiHandles => {
            handles.push(HandleInfo {
                name: "toolbar:doc.create_body".to_owned(),
                x: 10.0,
                y: 40.0,
                width: 48.0,
                height: 24.0,
                command: Some("doc.create_body".to_owned()),
                params: None,
                enabled: true,
            });
            handles.push(HandleInfo {
                name: "furniture:spacer".to_owned(),
                x: 60.0,
                y: 40.0,
                width: 12.0,
                height: 24.0,
                command: None,
                params: None,
                enabled: true,
            });
        }
        SeedKind::WithRecoveredAutosave => {
            let mut tmp_sess = Session::new();
            let mut tmp_core = AgentCore::new();
            let ui = ui_for_session(&tmp_core, &tmp_sess, Vec::new());
            call_core(
                &mut tmp_core,
                &mut tmp_sess,
                registry,
                &ui,
                "doc.create_body",
                json!({}),
                allow.clone(),
            );
            std::fs::write(&ctx.autosave_file, program::save(&tmp_sess).to_text())
                .expect("write autosave file");
        }
        SeedKind::WithCustomFeature => {
            super::custom_feature_contracts::seed(registry, &mut session)
        }
    }

    (session, core, handles)
}

fn face_id_by_normal(session: &Session, feature_id: &str, target: [f64; 3]) -> u64 {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    let target_n = cadio_model::Vector3::new(target[0], target[1], target[2]);
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find_map(|f| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.dot(target_n) > 0.99 => {
                Some(f.id.value())
            }
            _ => None,
        })
        .unwrap_or_else(|| body.shells[0].faces[0].id.value())
}

fn top_face_id(session: &Session, feature_id: &str) -> u64 {
    face_id_by_normal(session, feature_id, [0.0, 0.0, 1.0])
}

fn cylinder_face_id(session: &Session, feature_id: &str) -> u64 {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .find_map(|f| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Cylinder { .. }) => Some(f.id.value()),
            _ => None,
        })
        .expect("cylindrical face")
}

fn first_edge_id(session: &Session, feature_id: &str) -> u64 {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("feature body");
    body.edges.first().map(|e| e.id.value()).unwrap_or(0)
}

/// One box part as a `.cadio` document, so a link to it reads a real file.
fn write_leaf_document(path: &Path, width: f64) {
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    let registry = Registry::new(builtin());
    registry
        .call(
            "doc.create_body",
            json!({ "name": "plate", "width": width, "height": 10.0, "below": 2.5, "above": 2.5 }),
            &mut session,
            &ui,
        )
        .expect("leaf body");
    std::fs::write(path, program::save(&session).to_text()).expect("write leaf document");
}

fn write_unsewn_six_face_step(path: &Path) {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let text = step_text(&box_, Unit::Millimetre).expect("step text");
    let edge_curve_line = text
        .lines()
        .find(|l| l.contains("=EDGE_CURVE("))
        .expect("edge curve")
        .to_owned();
    let orig_id = edge_curve_line.split('=').next().unwrap().trim().to_owned();
    let max_id: u64 = text
        .lines()
        .filter_map(|l| l.strip_prefix('#')?.split('=').next()?.trim().parse().ok())
        .max()
        .unwrap_or(1000);
    let dup_id = format!("#{}", max_id + 1);
    let dup_line = edge_curve_line.replacen(&orig_id, &dup_id, 1);
    let mut replaced = false;
    let mut out_lines = Vec::new();
    for line in text.lines() {
        if !replaced && line.contains("=ORIENTED_EDGE(") && line.contains(&format!("{orig_id},")) {
            out_lines.push(line.replacen(&format!("{orig_id},"), &format!("{dup_id},"), 1));
            replaced = true;
        } else {
            out_lines.push(line.to_owned());
        }
        if line == edge_curve_line {
            out_lines.push(dup_line.clone());
        }
    }
    assert!(replaced);
    std::fs::write(path, out_lines.join("\n") + "\n").expect("write unsewn STEP");
}

fn sample_dxf() -> &'static str {
    "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
     0\nSECTION\n2\nENTITIES\n\
     0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n\
     10\n0.0\n20\n0.0\n\
     10\n12.0\n20\n0.0\n\
     10\n12.0\n20\n8.0\n\
     10\n0.0\n20\n8.0\n\
     0\nENDSEC\n0\nEOF\n"
}

fn sample_svg() -> &'static str {
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
  <rect x="0" y="0" width="20" height="10" />
</svg>
"#
}

fn write_fast_design_project(dir: &Path) {
    std::fs::create_dir_all(dir.join("src")).expect("create design src");
    std::fs::write(
        dir.join("Cadio.toml"),
        "[project]\nname = \"mini\"\nunits = \"mm\"\nkernel = \"cadio-kernel 0.4.1\"\n\n\
         [design]\ncrate = \".\"\nbuilder = \"python3 builder.py\"\nentry = [\"frame\"]\n",
    )
    .expect("write Cadio.toml");
    std::fs::write(
        dir.join("src/lib.rs"),
        "use cadio_design::{Part, body_command};\n\
         pub fn frame() -> Part {\n\
             Part::new(\"frame\")\n\
                 .feature(\"wall\", body_command(20.0, 10.0, 5.0, 5.0))\n\
                 .expect(\"distinct\")\n\
         }\n",
    )
    .expect("write lib.rs");
    std::fs::write(
        dir.join("builder.py"),
        r##"import re, sys, json
from pathlib import Path

verb = sys.argv[1] if len(sys.argv) > 1 else "emit"
root = Path(__file__).resolve().parent
src = (root / "src/lib.rs").read_text()
m = re.search(r'Part::new\("([^"]+)"\)', src)
part = m.group(1) if m else "frame"
if verb == "emit":
    lines = src.splitlines()
    print("# cadio-document 2")
    print(f"! id {part}")
    print(f"! name {part}")
    print("! units mm")
    for idx, line in enumerate(lines, 1):
        bm = re.search(r'\.feature\("([^"]+)",\s*body_command\(([^)]+)\)\)', line)
        if bm:
            fid = bm.group(1)
            nums = [float(x.strip()) for x in bm.group(2).split(",")]
            params = json.dumps({"width": nums[0], "height": nums[1], "below": nums[2], "above": nums[3]})
            print(f"+ {part}/{fid} doc.create_body {params} @ src/lib.rs:{idx}")
        sm = re.search(r'\.feature\("([^"]+)",\s*cadio_model::commands::Command::Shell\(.*?wall:\s*([0-9.]+)', line)
        if sm:
            fid = sm.group(1)
            wall = float(sm.group(2))
            params = json.dumps({"id": f"{part}/wall", "wall": wall, "open": "top"})
            print(f"+ {part}/{fid} doc.shell {params} @ src/lib.rs:{idx}")
elif verb == "check":
    print("# kernel=cadio-kernel 0.4.1  units=mm  tol=0.0000001")
    print(f"rule   min_wall(1.0)          {part:20s}    5.00  ok")
"##,
    )
    .expect("write builder.py");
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
    use SeedKind::*;
    use UndoContract::*;
    let mut specs = vec![
        // ---- System & Observe ----
        ContractSpec {
            id: "system.press",
            seed: WithUiHandles,
            undo: ChannelOrDispatch,
            valid_params: |_| json!({ "name": "toolbar:doc.create_body" }),
            invalid_params: |_| json!({ "name": "furniture:spacer" }),
            expect_result_keys: &["name", "command", "result"],
            result_check: Some(|r| r["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "system.commands",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["commands"],
            result_check: Some(|r| r["commands"].as_array().is_some_and(|a| !a.is_empty())),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.program",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["text", "digest", "records"],
            result_check: Some(|r| r["records"].as_u64() == Some(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.document",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["name", "unit", "source", "revision", "features"],
            result_check: Some(|r| r["features"].as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.ui",
            seed: SelectedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["theme", "projection", "grid", "display", "material"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.tabs",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "count", "tabs"],
            result_check: Some(|r| r["count"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.clash",
            seed: TwoBoxesThrough,
            undo: ReadOnly,
            valid_params: |_| json!({ "highlight": false }),
            invalid_params: |_| json!({ "a": "missing_body" }),
            expect_result_keys: &["clashes", "entities", "highlighted"],
            result_check: Some(|r| !r["clashes"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.measure",
            seed: SelectedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[
                "kind",
                "primary_label",
                "primary_value",
                "formatted",
                "unit",
                "details",
                "entities",
            ],
            result_check: Some(|r| r["entities"].as_array().is_some_and(|a| !a.is_empty())),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.handles",
            seed: WithUiHandles,
            undo: ReadOnly,
            valid_params: |_| json!({ "prefix": "toolbar:" }),
            invalid_params: bogus,
            expect_result_keys: &["handles"],
            result_check: Some(|r| r["handles"].as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.hlr_projection",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "view": "iso" }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["view", "segment_count", "visible", "svg"],
            result_check: Some(|r| r["svg"].as_str().is_some_and(|s| s.contains("<svg"))),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.drawing_sheet",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "include_section": true }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["views", "linear_annotations", "title_block"],
            result_check: Some(|r| r["views"].as_array().is_some_and(|v| v.len() == 5)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.tangent_chain",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id, "seed_edge": 0 }),
            invalid_params: |c| json!({ "id": c.body_id, "seed_edge": 999 }),
            expect_result_keys: &["edges", "edge_ids"],
            result_check: Some(|r| !r["edges"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.recognize_features",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["holes", "total", "features"],
            result_check: Some(|r| r["holes"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.report",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[
                "source", "bodies", "faces", "volume", "area", "claims", "refusals",
            ],
            result_check: Some(|r| r["bodies"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.sketch",
            seed: ProfileBox,
            undo: ReadOnly,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_sketch" }),
            expect_result_keys: &["sketches"],
            result_check: Some(|r| r["sketches"].as_array().is_some_and(|s| s.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.bom",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &[],
            result_check: Some(|r| r.as_array().is_some_and(|a| a.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.facts",
            seed: HoledBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["bodies"],
            result_check: Some(|r| {
                r["bodies"].as_array().is_some_and(|b| {
                    b.len() == 1
                        && b[0]["planes"].as_array().is_some_and(|p| !p.is_empty())
                        && b[0]["cylinders"].as_array().is_some_and(|c| c.len() == 1)
                })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.lint",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: |_| json!({ "min_wall": -1.0 }),
            expect_result_keys: &["clean"],
            result_check: Some(|r| *r == json!({ "clean": true })),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.configurations",
            seed: WithParamsAndConfigs,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "configurations"],
            result_check: Some(|r| r["configurations"].as_array().is_some_and(|c| c.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.parameters",
            seed: WithParamsAndConfigs,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["parameters", "bindings"],
            result_check: Some(|r| !r["parameters"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.rust_dsl",
            seed: WithRustDsl,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["source", "complete", "part_entries"],
            result_check: Some(|r| r["complete"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.ast_ownership",
            seed: WithRustDsl,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "entries"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.mates",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["roots", "mates"],
            result_check: Some(|r| r["mates"].as_array().is_some_and(|m| m.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.assembly_dof",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["dof", "rank", "residual", "status", "mate_count"],
            result_check: Some(|r| r["mate_count"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.brep_scope",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["features"],
            result_check: Some(|r| r["features"].is_array()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.kinematic_sweep",
            seed: WithAssemblyMates,
            undo: ReadOnly,
            valid_params: |c| {
                json!({
                    "target": c.second_id,
                    "waypoints": [[30.0, 0.0, 0.0], [35.0, 0.0, 0.0]],
                    "check_interference": true
                })
            },
            invalid_params: |_| {
                json!({
                    "target": "",
                    "waypoints": [[0.0, 0.0, 0.0]]
                })
            },
            expect_result_keys: &[
                "target",
                "converged",
                "max_residual",
                "has_clash",
                "waypoints",
            ],
            result_check: Some(|r| {
                r["waypoints"].is_array() && r["waypoints"].as_array().map(|w| w.len()) == Some(2)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "observe.design",
            seed: WithDesignProject,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["parts", "header", "status", "findings"],
            result_check: None,
            needs_allow_paths: false,
        },
        // ---- View & Orient & Display ----
        ContractSpec {
            id: "view.fit",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["target", "distance", "yaw", "pitch", "projection"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.zoom_feature",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["target", "distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.orbit",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "yaw": 0.25, "pitch": 0.1 }),
            invalid_params: |_| json!({ "yaw": "not_a_number", "pitch": 0.1 }),
            expect_result_keys: &["yaw", "pitch"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.pan",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "dx": 10.0, "dy": -5.0 }),
            invalid_params: |_| json!({ "dx": "bad", "dy": 0.0 }),
            expect_result_keys: &["target"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.zoom",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "factor": 0.8 }),
            invalid_params: |_| json!({ "factor": "bad" }),
            expect_result_keys: &["distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.projection",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "projection": "orthographic" }),
            invalid_params: |_| json!({ "projection": "isometric_bogus" }),
            expect_result_keys: &["projection"],
            result_check: Some(|r| r["projection"] == json!("orthographic")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.normal_to",
            seed: SelectedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0 }),
            invalid_params: |c| json!({ "entity": c.body_id }),
            expect_result_keys: &["target", "distance"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.section",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true, "axis": "z", "offset": 0.0 }),
            invalid_params: |_| json!({ "axis": "invalid_axis" }),
            expect_result_keys: &["enabled", "axis", "offset", "flip"],
            result_check: Some(|r| r["enabled"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.named",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "name": "iso" }),
            invalid_params: |_| json!({ "name": "mars" }),
            expect_result_keys: &["target", "distance", "yaw", "pitch"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.toggle_grid",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["grid"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.style",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "style": "wireframe" }),
            invalid_params: |_| json!({ "style": "neon" }),
            expect_result_keys: &["style", "pick_filter", "changed"],
            result_check: Some(|r| r["style"] == json!("wireframe")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.material",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "material": "aluminum" }),
            invalid_params: |_| json!({ "material": "unobtanium" }),
            expect_result_keys: &["material", "changed"],
            result_check: Some(|r| r["material"] == json!("aluminum")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.explode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "factor": 25.0, "open": true }),
            invalid_params: |_| json!({ "factor": 250.0 }),
            expect_result_keys: &["factor", "open"],
            result_check: Some(|r| r["factor"] == json!(25.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.style_next",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["style", "pick_filter", "changed"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "view.capture",
            seed: ExtrudedBox,
            undo: ReadOnly,
            valid_params: |_| json!({ "width": 64, "height": 48 }),
            invalid_params: |_| json!({ "width": "wide" }),
            expect_result_keys: &["data", "mime", "width", "height"],
            result_check: Some(|r| r["mime"] == json!("image/png") && r["width"] == json!(64)),
            needs_allow_paths: false,
        },
        // ---- Selection ----
        ContractSpec {
            id: "select.hover",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 100.0, "y": 100.0 }),
            invalid_params: |_| json!({ "x": "bad", "y": 0.0 }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.at",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 100.0, "y": 100.0, "additive": false }),
            invalid_params: |_| json!({ "x": 0.0, "y": 0.0, "additive": "yes" }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.hover_entity",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id }),
            invalid_params: bogus,
            expect_result_keys: &["filter", "preselect", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.entity",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "additive": false }),
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.next",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.hover_face",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0 }),
            invalid_params: |_| json!({ "entity": 42, "index": 0 }),
            expect_result_keys: &["filter", "preselect"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.face",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "index": 0, "additive": false }),
            invalid_params: |_| json!({ "entity": "f1", "index": "bad" }),
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(|p| p.len() == 1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.clear",
            seed: SelectedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["picks"].as_array().is_some_and(Vec::is_empty)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.filter",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "filter": "edges" }),
            invalid_params: |_| json!({ "filter": "vertices_bad" }),
            expect_result_keys: &["filter", "picks"],
            result_check: Some(|r| r["filter"] == json!("edges")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.box",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x0": 0.0, "y0": 0.0, "x1": 640.0, "y1": 480.0, "mode": "crossing", "additive": false }),
            invalid_params: |_| json!({ "x0": "bad", "y0": 0.0, "x1": 10.0, "y1": 10.0 }),
            expect_result_keys: &["filter", "picks"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "select.box_mode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true }),
            invalid_params: |_| json!({ "enabled": "yes" }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        // ---- Pending Builder ----
        ContractSpec {
            id: "doc.begin_body",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "name": "box_preview" }),
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision", "undo_depth"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.begin_cylinder",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_cylinder")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.begin",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "command": "doc.create_body", "params": { "width": 12.0 } }),
            invalid_params: |_| json!({ "command": "doc.invented", "params": {} }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["command"] == json!("doc.create_body")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_pending_param",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "key": "width", "value": 15.0 }),
            invalid_params: |_| json!({ "key": "width", "value": 9999.0 }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["params"]["width"] == json!(15.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.preview_body_size",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "size": 4.0 }),
            invalid_params: |_| json!({ "size": "big" }),
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"]["size"] == json!(4.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.commit_body",
            seed: PendingBody,
            undo: DocUndo,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["created", "revision", "undo_depth"],
            result_check: Some(|r| r["created"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cancel_body",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["pending", "revision"],
            result_check: Some(|r| r["pending"].is_null()),
            needs_allow_paths: false,
        },
        // ---- Document Lifecycle & File I/O ----
        ContractSpec {
            id: "doc.recent",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["entries", "autosave"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.recover",
            seed: WithRecoveredAutosave,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.autosave_file.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_autosave.cadio").display().to_string() }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.discard_recovery",
            seed: Empty,
            undo: FileIoOrLifecycle,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["discarded"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.load_text",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "text": "# cadio-document 2\n! id doc\n! name doc\n! units mm\n+ h1 doc.create_body {\"width\":10.0,\"height\":10.0,\"below\":5.0,\"above\":5.0}\n"
                })
            },
            invalid_params: |_| json!({ "text": "" }),
            expect_result_keys: &["ran", "features"],
            result_check: Some(|r| r["ran"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.apply_rust_dsl",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "source": "use cadio_design::{Part, body_command};\npub fn p() -> Part { Part::new(\"p\").feature(\"b\", body_command(12.0, 8.0, 4.0, 4.0)).unwrap() }\n"
                })
            },
            invalid_params: |_| json!({ "source": "fn broken( { {" }),
            expect_result_keys: &["records", "parameters", "bindings", "revision", "features"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.new",
            seed: Empty,
            undo: FileIoOrLifecycle,
            valid_params: |_| json!({ "unit": "mm", "discard": true }),
            invalid_params: |_| json!({ "unit": "furlong", "discard": true }),
            expect_result_keys: &["name", "dirty", "records"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.save",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.tmp.path("saved_out.cadio").display().to_string() }),
            invalid_params: |_| json!({ "path": "/etc/cadio-contract-escape.cadio" }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["dirty"] == json!(false) && r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.open",
            seed: WithSavedDoc,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.saved_doc.display().to_string(), "discard": true }),
            invalid_params: |c| json!({ "path": c.tmp.path("does_not_exist.cadio").display().to_string(), "discard": true }),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: Some(|r| r["records"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.patch",
            seed: WithSavedDoc,
            undo: ReadOnly,
            valid_params: |c| json!({ "path": c.patched_doc.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("no_patch.cadio").display().to_string() }),
            expect_result_keys: &["text", "digest", "base_digest", "changes", "drift"],
            result_check: Some(|r| r["drift"].as_array().is_some_and(Vec::is_empty)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.apply_patch",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |c| json!({"path":c.patched_doc,"base_digest":c.review["base_digest"],"expected_digest":c.review["digest"]}),
            invalid_params: |c| json!({"path":c.patched_doc,"base_digest":"stale","expected_digest":c.review["digest"]}),
            expect_result_keys: &["path", "name", "dirty", "records"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.compare",
            seed: WithSavedDoc,
            undo: ReadOnly,
            valid_params: |c| json!({ "path": c.patched_doc.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("no_cmp.cadio").display().to_string() }),
            expect_result_keys: &["added", "removed", "changed", "unchanged", "volumes"],
            result_check: None,
            needs_allow_paths: true,
        },
        // ---- Export & Import ----
        ContractSpec {
            id: "doc.export_stl",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.stl").display().to_string(), "binary": false }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.stl").display().to_string() }),
            expect_result_keys: &["path", "triangles", "id", "format"],
            result_check: Some(|r| r["triangles"].as_u64() == Some(12)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_step",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.step").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.step").display().to_string() }),
            expect_result_keys: &["path", "faces", "id"],
            result_check: Some(|r| r["faces"] == json!(6)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_3mf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.3mf").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.3mf").display().to_string() }),
            expect_result_keys: &["path", "objects", "triangles", "bytes"],
            result_check: Some(|r| r["objects"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_gltf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.glb").display().to_string() }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.glb").display().to_string() }),
            expect_result_keys: &["path", "objects", "triangles", "bytes", "format"],
            result_check: Some(|r| r["format"] == json!("glb")),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_dxf",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.dxf").display().to_string(), "view": "iso" }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.dxf").display().to_string() }),
            expect_result_keys: &["path", "view", "segments", "visible"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_svg",
            seed: ExtrudedBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.svg").display().to_string(), "view": "front" }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.svg").display().to_string() }),
            expect_result_keys: &["path", "view", "segments", "visible"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.export_pdf",
            seed: HoledBox,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "id": c.body_id, "path": c.tmp.path("out.pdf").display().to_string(), "include_section": true }),
            invalid_params: |c| json!({ "id": "missing", "path": c.tmp.path("bad.pdf").display().to_string() }),
            expect_result_keys: &[
                "path",
                "bytes",
                "segments",
                "section_included",
                "title_block",
            ],
            result_check: Some(|r| r["bytes"].as_u64().unwrap_or(0) > 100),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.create_drawing_sheet",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "plate_sheet", "size": "a3" }),
            invalid_params: |_| json!({ "name": "   " }),
            expect_result_keys: &["name", "size_mm", "origin_mm", "views"],
            result_check: Some(|r| r["name"] == json!("plate_sheet") && r["views"] == json!([])),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_view",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "sheet": "sheet1",
                    "view": "detail",
                    "kind": "detail",
                    "parent": "front",
                    "crop_center_mm": [0.0, 0.0],
                    "crop_radius_mm": 4.0,
                    "origin_mm": [160.0, 40.0],
                    "scale": 2.0,
                })
            },
            invalid_params: |_| json!({ "sheet": "missing_sheet", "view": "top" }),
            expect_result_keys: &["name", "size_mm", "origin_mm", "views"],
            result_check: Some(|r| {
                r["views"].as_array().is_some_and(|views| {
                    views
                        .iter()
                        .any(|view| view["name"] == json!("detail") && view["scale"] == json!(2.0))
                })
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.add_drawing_annotation",
            seed: WithDrawingSheet,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "kind": "linear",
                    "body": c.body_id,
                    "entity_id": c.edge_id,
                    "start_mm": [-10.0, 0.0],
                    "end_mm": [10.0, 0.0],
                    "tolerance": "symmetric",
                    "plus_minus": 0.05,
                    "datums": ["A"],
                })
            },
            // The same straight edge can supply a linear dimension, but has no diameter.
            invalid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "view": "front",
                    "kind": "diameter",
                    "body": c.body_id,
                    "entity_id": c.edge_id,
                })
            },
            expect_result_keys: &[
                "sheet",
                "view",
                "index",
                "label",
                "value_mm",
                "tolerance",
                "datums",
                "body",
            ],
            result_check: Some(|r| {
                r["body"].as_str().is_some_and(|body| !body.is_empty())
                    && r["value_mm"].as_f64().is_some_and(|value| value > 0.0)
                    && r["datums"] == json!(["A"])
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.export_drawing_sheet",
            seed: WithDrawingSheet,
            undo: FileIoOrLifecycle,
            valid_params: |c| {
                json!({
                    "sheet": "sheet1",
                    "path": c.tmp.path("sheet.dxf").display().to_string(),
                })
            },
            invalid_params: |c| {
                json!({
                    "sheet": "missing_sheet",
                    "path": c.tmp.path("bad.dxf").display().to_string(),
                })
            },
            expect_result_keys: &[
                "path",
                "format",
                "bytes",
                "views",
                "curves",
                "annotations",
                "callouts",
                "size_mm",
            ],
            result_check: Some(|r| {
                r["format"] == json!("dxf")
                    && r["bytes"].as_u64().unwrap_or(0) > 100
                    && r["views"] == json!(["front"])
            }),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_assembly",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.step_assembly.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_asm.step").display().to_string() }),
            expect_result_keys: &["instances", "created", "volume", "revision"],
            result_check: Some(|r| r["instances"].as_u64().unwrap_or(0) >= 1),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_subassembly",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.subassembly_file.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_sub.cadio").display().to_string() }),
            expect_result_keys: &[
                "definitions",
                "occurrences",
                "created",
                "subassembly",
                "volume",
            ],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.link_component",
            seed: WithSavedDoc,
            undo: DocUndo,
            valid_params: |_| json!({ "path": "leaf.cadio", "definition": "leaf" }),
            // A link names a file inside the project; one that climbs out is what it may not name.
            invalid_params: |_| json!({ "path": "../outside.cadio", "definition": "leaf" }),
            expect_result_keys: &[
                "definition",
                "definitions",
                "occurrences",
                "created",
                "source",
                "parts",
            ],
            result_check: Some(|r| r["definition"] == json!("leaf")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.reload_links",
            seed: WithLinkedComponent,
            undo: DocUndo,
            valid_params: |_| json!({ "definition": "late" }),
            invalid_params: |_| json!({ "definition": "missing_link" }),
            expect_result_keys: &["reloaded", "unchanged", "failures", "rebinds"],
            result_check: Some(|r| {
                r["failures"].as_array().is_some_and(|a| a.is_empty())
                    && r["reloaded"].as_array().is_some_and(|a| a.len() == 1)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.import_step",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.step_solid.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.step").display().to_string() }),
            expect_result_keys: &["id", "name", "closed", "open_edges", "warnings"],
            result_check: None,
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_dxf",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.dxf_file.display().to_string(), "above": 4.0, "below": 4.0 }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.dxf").display().to_string() }),
            expect_result_keys: &["ids", "profiles", "unit"],
            result_check: Some(|r| r["profiles"] == json!(1)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "doc.import_svg",
            seed: Empty,
            undo: DocUndo,
            valid_params: |c| json!({ "path": c.svg_file.display().to_string(), "above": 4.0, "below": 4.0 }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing.svg").display().to_string() }),
            expect_result_keys: &["ids", "profiles", "unit"],
            result_check: Some(|r| r["profiles"] == json!(1)),
            needs_allow_paths: true,
        },
        // ---- Solid Construction & Modeling ----
        ContractSpec {
            id: "doc.create_cylinder",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "radius": 5.0, "height": 10.0 }),
            invalid_params: |_| json!({ "radius": -2.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1") && r["volume"].as_f64().unwrap() > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_slot",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "length": 30.0, "width": 8.0, "height": 10.0 }),
            invalid_params: |_| json!({ "length": 4.0, "width": 10.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_profile",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]], "below": 3.0, "above": 3.0 }),
            invalid_params: |_| json!({ "points": [[0.0, 0.0], [1.0, 0.0]] }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.revolve",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "inner": 2.0, "outer": 5.0, "height": 6.0, "axis": "z", "angle": 360.0 }),
            invalid_params: |_| json!({ "inner": 8.0, "outer": 5.0, "height": 6.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| r["id"] == json!("f1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_body",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            invalid_params: |_| json!({ "width": -5.0, "height": 10.0 }),
            expect_result_keys: &["id", "name", "faces", "volume"],
            result_check: Some(|r| {
                r["id"] == json!("f1") && (r["volume"].as_f64().unwrap() - 2000.0).abs() < 1e-4
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fixture_add_body",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "fixture_box" }),
            invalid_params: bogus,
            expect_result_keys: &["created", "revision"],
            result_check: Some(|r| r["created"] == json!(["f1"])),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.sweep",
            seed: TwoProfilesLoft,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "on": c.body_id,
                    "spine": { "kind": "line", "start": [0.0, 0.0, 0.0], "end": [0.0, 0.0, 15.0] }
                })
            },
            invalid_params: |_| json!({ "on": "missing_profile" }),
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.loft",
            seed: TwoProfilesLoft,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "sections": [{ "feature": c.body_id }, { "feature": c.second_id }]
                })
            },
            invalid_params: |c| json!({ "sections": [{ "feature": c.body_id }] }),
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.extrude_to_limit",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                    "limit": "offset",
                    "offset": 10.0,
                    "thickness": 1.0
                })
            },
            invalid_params: |_| {
                json!({
                    "points": [[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]],
                    "limit": "next",
                    "target": ""
                })
            },
            expect_result_keys: &["id", "name", "volume"],
            result_check: Some(|r| r["volume"].as_f64().unwrap_or(0.0) > 100.0),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_datum_plane",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "dp1", "plane": "xy", "offset": 10.0 }),
            invalid_params: |_| json!({ "name": "", "plane": "xy", "offset": 10.0 }),
            expect_result_keys: &["id", "name", "datum"],
            result_check: Some(|r| r["datum"]["kind"] == json!("plane")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.create_datum_axis",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "ax1", "origin": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, 1.0] }),
            invalid_params: |_| json!({ "name": "ax_bad", "origin": [0.0, 0.0, 0.0], "direction": [0.0, 0.0, 0.0] }),
            expect_result_keys: &["id", "name", "datum"],
            result_check: Some(|r| r["datum"]["kind"] == json!("axis")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_feature",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "id": "missing_or_fixture", "size": 2.0 }), // overridden below
            invalid_params: |_| json!({ "id": "missing_feature", "size": 2.0 }),
            expect_result_keys: &["id", "size"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cut_hole",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 3.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 200.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"] == json!(7)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.union_rod",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 2.5, "reach": 4.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": -1.0, "reach": 4.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 1.5 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 50.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.chamfer",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "edge_ids": [c.edge_id], "distance": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "edges": [], "distance": 1.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_variable",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "edge_id": c.edge_id, "r0": 0.6, "r1": 1.4 }),
            invalid_params: |c| json!({ "id": c.body_id, "edge_id": 999999, "r0": 0.6, "r1": 1.4 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() > 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_tritangent",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.neg_y_face_id,
                    "face_b": c.pos_y_face_id,
                    "face_c_remove": c.pos_x_face_id
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face_a": c.neg_y_face_id,
                    "face_b": c.neg_y_face_id,
                    "face_c_remove": c.pos_x_face_id
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: Some(|r| r["faces"].as_u64().unwrap_or(0) >= 6),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.draft",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "faces": [2],
                    "neutral_plane": "xy",
                    "pull_direction": "z",
                    "angle_degrees": 4.0
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "faces": [],
                    "neutral_plane": "xy",
                    "pull_direction": "z",
                    "angle_degrees": 4.0
                })
            },
            expect_result_keys: &["id", "faces", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.offset_faces",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "distance": 2.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "distance": -50.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.move_faces",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id], "translation": [0.0, 0.0, 2.0] }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [], "translation": [0.0, 0.0, 2.0] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.replace_face",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face": c.top_face_id,
                    "surface": { "kind": "plane", "origin": [0.0, 0.0, 7.0], "normal": [0.0, 0.0, 1.0] },
                    "sense": "forward"
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "face": 999999,
                    "surface": { "kind": "plane", "origin": [0.0, 0.0, 7.0], "normal": [0.0, 0.0, 1.0] },
                    "sense": "forward"
                })
            },
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 2400.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_faces",
            seed: HoledBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "faces": [c.hole_cyl_face_id] }),
            invalid_params: |c| json!({ "id": c.body_id, "faces": [c.top_face_id] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.defeature",
            seed: HoledBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "mode": "holes" }),
            invalid_params: |c| json!({ "id": c.body_id, "mode": "faces", "faces": [] }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.heal",
            seed: WithOpenStep,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["id", "sewn_edges", "closed_after"],
            result_check: Some(|r| r["closed_after"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.concatenate_surfaces",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| json!({ "patches": [flat_patch_spec()], "continuity": "G1" }),
            invalid_params: |_| json!({ "patches": [], "continuity": "G1" }),
            expect_result_keys: &["id", "faces", "area"],
            result_check: Some(|r| r["faces"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fill_n_sided",
            seed: Empty,
            undo: DocUndo,
            valid_params: |_| {
                json!({
                    "curves": [
                        line_curve_spec([0.0, 0.0, 0.0], [10.0, 0.0, 0.0]),
                        line_curve_spec([10.0, 0.0, 0.0], [0.0, 10.0, 0.0]),
                        line_curve_spec([0.0, 10.0, 0.0], [0.0, 0.0, 0.0]),
                    ],
                    "tangents": [[0.0, 1.0, 0.0], [-1.0, -1.0, 0.0], [1.0, 0.0, 0.0]],
                })
            },
            invalid_params: |_| json!({ "curves": [], "tangents": [] }),
            expect_result_keys: &["id", "faces", "area"],
            result_check: Some(|r| r["faces"].as_u64().unwrap() >= 3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.occurrence",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "x": 30.0, "y": 0.0, "z": 0.0 }),
            invalid_params: |_| json!({ "definition": "missing_def" }),
            expect_result_keys: &["id", "placement"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.pattern_linear",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "direction": [1.0, 0.0, 0.0], "count": 2, "spacing": 25.0 }),
            invalid_params: |c| json!({ "definition": c.body_id, "direction": [0.0, 0.0, 0.0], "count": 2, "spacing": 25.0 }),
            expect_result_keys: &["definition", "count", "created"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.pattern_circular",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "definition": c.body_id, "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 1.0], "count": 3, "angle_degrees": 360.0 }),
            invalid_params: |c| json!({ "definition": c.body_id, "origin": [0.0, 0.0, 0.0], "axis": [0.0, 0.0, 0.0], "count": 3, "angle_degrees": 360.0 }),
            expect_result_keys: &["definition", "count", "created"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.place",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "x": 12.0, "y": -3.0, "z": 1.0 }),
            invalid_params: |_| json!({ "id": "missing_body", "x": 12.0 }),
            expect_result_keys: &["id", "placement"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_params",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "params": { "width": 30.0 } }),
            invalid_params: |c| json!({ "id": c.body_id, "params": { "bogus_key": 10.0 } }),
            expect_result_keys: &["id", "volume"],
            result_check: Some(|r| (r["volume"].as_f64().unwrap() - 3000.0).abs() < 1e-3),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_four",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "radius": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "radius": 200.0 }),
            expect_result_keys: &["id", "faces"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fillet_top",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "segment": 0, "radius": 1.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "segment": 99, "radius": 1.0 }),
            expect_result_keys: &["id", "faces"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.dimension",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "segment": 0, "kind": "length", "value": 25.0 }),
            invalid_params: |c| json!({ "id": c.body_id, "segment": 99, "kind": "length", "value": 25.0 }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_arc",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "from": [0.0, 0.0],
                    "through": [10.0, -3.0],
                    "to": [20.0, 0.0]
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "from": [99.0, 99.0],
                    "through": [100.0, 100.0],
                    "to": [101.0, 101.0]
                })
            },
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_constraints",
            seed: ProfileBox,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": c.body_id,
                    "constraints": [{ "kind": "horizontal", "segment": 0 }]
                })
            },
            invalid_params: |c| {
                json!({
                    "id": c.body_id,
                    "constraints": [{ "kind": "horizontal", "segment": 999 }]
                })
            },
            expect_result_keys: &["id", "constraints"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "depth_p", "expr": "w * 0.5" }),
            invalid_params: |_| json!({ "name": "123bad", "expr": "10" }),
            expect_result_keys: &["name", "expr", "value"],
            result_check: Some(|r| r["value"] == json!(12.5)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "unused_p" }),
            invalid_params: |_| json!({ "name": "nonexistent_p" }),
            expect_result_keys: &["removed"],
            result_check: Some(|r| r["removed"] == json!("unused_p")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.bind_parameter",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |c| json!({ "record_id": c.body_id, "field": "width", "expr": "w" }),
            invalid_params: |_| json!({ "record_id": "missing_rec", "field": "width", "expr": "w" }),
            expect_result_keys: &["target", "expr", "value", "bound"],
            result_check: Some(|r| r["bound"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg2", "parameters": { "w": 40.0 } }),
            invalid_params: |_| json!({ "name": "", "parameters": { "w": 40.0 } }),
            expect_result_keys: &["name", "parameters", "active"],
            result_check: Some(|r| r["name"] == json!("cfg2")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg1" }),
            invalid_params: |_| json!({ "name": "missing_cfg" }),
            expect_result_keys: &["removed", "was_active"],
            result_check: Some(|r| r["removed"] == json!("cfg1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.activate_configuration",
            seed: WithParamsAndConfigs,
            undo: DocUndo,
            valid_params: |_| json!({ "name": "cfg1" }),
            invalid_params: |_| json!({ "name": "missing_cfg" }),
            expect_result_keys: &["active", "parameters", "bindings"],
            result_check: Some(|r| r["active"] == json!("cfg1")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_title_block",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |_| json!({ "title": "Bracket", "part_number": "BR-01", "author": "Ada", "revision": "A" }),
            invalid_params: |_| json!({ "title": "   " }),
            expect_result_keys: &["title", "part_number", "author", "revision"],
            result_check: Some(|r| r["title"] == json!("Bracket")),
            needs_allow_paths: false,
        },
        // ---- Booleans & Dress-up ----
        ContractSpec {
            id: "doc.combine",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "union" }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing", "operation": "union" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.partition",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "bodies": [c.body_id, c.second_id], "keep": "all_volumes" }),
            invalid_params: |c| json!({ "bodies": [c.body_id, "missing"], "keep": "all_volumes" }),
            expect_result_keys: &[
                "id",
                "features",
                "suppressed_ids",
                "volume_cells",
                "sheet_cells",
                "wire_cells",
            ],
            result_check: Some(|r| {
                r["features"].is_array()
                    && r["suppressed_ids"].as_array().map(|s| s.len()) == Some(2)
            }),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.cut",
            seed: BoxAndCylinder,
            undo: DocUndo,
            valid_params: |c| json!({ "target": c.body_id, "tool": c.second_id }),
            invalid_params: |c| json!({ "target": c.body_id, "tool": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_union",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_removal",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.combine_intersection",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.union",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.subtract",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.intersect",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id }),
            invalid_params: |c| json!({ "a": c.body_id, "b": "missing" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.boolean",
            seed: TwoBoxesStaggered,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "difference" }),
            invalid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "operation": "xor_bad" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.shell",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "wall": 1.5, "open": "top" }),
            invalid_params: |c| json!({ "id": c.body_id, "wall": 20.0 }),
            expect_result_keys: &["id", "faces", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.mirror",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "plane": "yz" }),
            invalid_params: |_| json!({ "id": "missing", "plane": "yz" }),
            expect_result_keys: &["id", "volume"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.fit",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "declared": 1.0, "tolerance": 0.1 }),
            invalid_params: |c| json!({ "a": c.body_id, "b": c.second_id, "declared": -5.0 }),
            expect_result_keys: &["id", "name"],
            result_check: None,
            needs_allow_paths: false,
        },
        // ---- Assembly Mates ----
        ContractSpec {
            id: "doc.mate",
            seed: TwoOccurrencesUnmated,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "m2",
                    "parent": { "entity": c.body_id, "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": c.second_id, "origin": [0.0, 0.0, -5.0], "normal": [0.0, 0.0, -1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "coincident" }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": "m_bad",
                    "parent": { "entity": c.body_id, "origin": [0.0, 0.0, 5.0], "normal": [0.0, 0.0, 1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "child": { "entity": c.body_id, "origin": [0.0, 0.0, -5.0], "normal": [0.0, 0.0, -1.0], "ref_axis": [1.0, 0.0, 0.0] },
                    "kind": { "kind": "coincident" }
                })
            },
            expect_result_keys: &["id", "parent_entity", "child_entity", "solved_placement"],
            result_check: Some(|r| r["id"] == json!("m2")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.remove_mate",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.mate_id }),
            invalid_params: |_| json!({ "id": "missing_mate" }),
            expect_result_keys: &["id", "removed"],
            result_check: Some(|r| r["removed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_mate_value",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.mate_id, "value": 12.0 }),
            invalid_params: |_| json!({ "id": "missing_mate", "value": 12.0 }),
            expect_result_keys: &["id", "scalar_value", "solved_placement"],
            result_check: Some(|r| r["scalar_value"] == json!(12.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.drag_dof",
            seed: WithAssemblyMates,
            undo: DocUndo,
            valid_params: |c| json!({ "target": c.second_id, "delta": [0.0, 2.0, 0.0], "commit": true }),
            invalid_params: |_| json!({ "target": "missing_occ", "delta": [0.0, 2.0, 0.0], "commit": true }),
            expect_result_keys: &["target", "committed", "placements", "dof"],
            result_check: Some(|r| r["committed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.mate_from_picks",
            seed: TwoOccurrencesUnmated,
            undo: DocUndo,
            valid_params: |c| {
                json!({
                    "id": "m_picks",
                    "parent_entity": c.body_id,
                    "parent_face": 0,
                    "child_entity": c.second_id,
                    "child_face": 1,
                    "kind": { "kind": "coincident" }
                })
            },
            invalid_params: |c| {
                json!({
                    "id": "m_self",
                    "parent_entity": c.body_id,
                    "parent_face": 0,
                    "child_entity": c.body_id,
                    "child_face": 1,
                    "kind": { "kind": "coincident" }
                })
            },
            expect_result_keys: &["id", "parent_entity", "child_entity"],
            result_check: Some(|r| r["id"] == json!("m_picks")),
            needs_allow_paths: false,
        },
        // ---- Feature Management & History ----
        ContractSpec {
            id: "doc.set_suppressed",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "suppressed": true }),
            invalid_params: |_| json!({ "id": "missing_body", "suppressed": true }),
            expect_result_keys: &["id", "suppressed"],
            result_check: Some(|r| r["suppressed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.set_hidden",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "hidden": true }),
            invalid_params: |_| json!({ "id": "missing_body", "hidden": true }),
            expect_result_keys: &["id", "hidden"],
            result_check: Some(|r| r["hidden"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.rename_feature",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id, "name": "RenamedBox" }),
            invalid_params: |_| json!({ "id": "missing_body", "name": "RenamedBox" }),
            expect_result_keys: &["id", "name"],
            result_check: Some(|r| r["name"] == json!("RenamedBox")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_features",
            seed: TwoBoxesThrough,
            undo: DocUndo,
            valid_params: |c| json!({ "ids": [c.second_id] }),
            invalid_params: |_| json!({ "ids": ["missing_body"] }),
            expect_result_keys: &["deleted", "remaining"],
            result_check: Some(|r| r["remaining"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.delete_feature",
            seed: ExtrudedBox,
            undo: DocUndo,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["deleted", "remaining"],
            result_check: Some(|r| r["remaining"] == json!(0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.undo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["changed", "revision", "undo_depth", "redo_depth"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.rollback",
            seed: TwoBoxesThrough,
            undo: HistoryNav,
            valid_params: |_| json!({ "index": 1 }),
            invalid_params: |_| json!({ "index": 99 }),
            expect_result_keys: &["changed", "rollback", "features", "revision"],
            result_check: Some(|r| r["rollback"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "doc.redo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty, // special-cased after doc.undo
            invalid_params: bogus,
            expect_result_keys: &["changed", "revision", "undo_depth", "redo_depth"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "edit.undo",
            seed: ExtrudedBox,
            undo: HistoryNav,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["undone"],
            result_check: Some(|r| r["undone"] == json!("document")),
            needs_allow_paths: false,
        },
        // ---- Sketch ----
        ContractSpec {
            id: "sketch.rounded",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "plane": "xy" }),
            invalid_params: |_| json!({ "plane": "bad_plane" }),
            expect_result_keys: &["open", "plane", "tool"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.begin",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "plane": "xz", "tool": "rect" }),
            invalid_params: |_| json!({ "on_face": true }),
            expect_result_keys: &["open", "plane", "tool"],
            result_check: Some(|r| r["open"] == json!(true) && r["plane"] == json!("xz")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.cancel",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.arc",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["arm"],
            result_check: Some(|r| r["arm"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.add",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 10.0, "y": 20.0 }),
            invalid_params: |_| json!({ "x": "bad", "y": 0.0 }),
            expect_result_keys: &["open", "add"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.hover",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 10.0, "y": 20.0 }),
            invalid_params: |_| json!({ "x": "bad", "y": 0.0 }),
            expect_result_keys: &["open", "hover"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.close",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open", "plane"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.set_depth",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "depth": 15.0 }),
            invalid_params: |_| json!({ "depth": "deep" }),
            expect_result_keys: &["depth"],
            result_check: Some(|r| r["depth"] == json!(15.0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.toggle_snap",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["toggle"],
            result_check: Some(|r| r["toggle"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.tool",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "tool": "circle" }),
            invalid_params: |_| json!({ "tool": "hexagon_bad" }),
            expect_result_keys: &["tool"],
            result_check: Some(|r| r["tool"] == json!("circle")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.edit",
            seed: ProfileBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_profile" }),
            expect_result_keys: &["open", "id", "plane", "points"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.move_vertex",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "index": 0, "x": 5.0, "y": 5.0 }),
            invalid_params: |_| json!({ "index": 0, "x": "bad", "y": 5.0 }),
            expect_result_keys: &["index", "x", "y"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.construction",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true }),
            invalid_params: |_| json!({ "enabled": "yes" }),
            expect_result_keys: &["enabled"],
            result_check: Some(|r| r["enabled"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.offset",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "distance": 2.0 }),
            invalid_params: |_| json!({ "distance": 0.0 }),
            expect_result_keys: &["distance", "applied"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.project_edges",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id }),
            invalid_params: |_| json!({ "entity": "missing_body" }),
            expect_result_keys: &["entity", "projected"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.project_reference",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "edge": 0 }),
            invalid_params: |_| json!({ "edge": 0 }),
            expect_result_keys: &["entity", "edge", "projected", "references"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.trim",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "segment": 0, "pick": [1.0, 2.0] }),
            invalid_params: |_| json!({ "segment": "bad" }),
            expect_result_keys: &["segment", "construction", "surviving", "points"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.mirror",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "axis_segment": 0 }),
            invalid_params: |_| json!({ "axis_segment": 0, "axis_construction": 1 }),
            expect_result_keys: &["mirrored", "points"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: cadio_model::commands::SKETCH_EXTEND,
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "segment": 0 }),
            invalid_params: |_| json!({ "segment": "bad" }),
            expect_result_keys: &["segment", "construction", "from", "to"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: cadio_model::commands::SKETCH_FILLET,
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "segment": 0, "other_segment": 1, "radius": 1.0 }),
            invalid_params: |_| json!({ "segment": 0, "other_segment": 1, "radius": -1.0 }),
            expect_result_keys: &[
                "segment",
                "other_segment",
                "radius",
                "tangent_length",
                "points",
            ],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: cadio_model::commands::SKETCH_CHAMFER,
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "segment": 0, "other_segment": 1, "distance1": 0.5, "distance2": 0.25 }),
            invalid_params: |_| json!({ "segment": 0, "other_segment": 1, "distance1": 0.0 }),
            expect_result_keys: &[
                "segment",
                "other_segment",
                "distance1",
                "distance2",
                "points",
            ],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.project_picked",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "face": 0 }),
            invalid_params: |c| json!({ "entity": c.body_id, "face": 0, "edge": 0 }),
            expect_result_keys: &["entity", "face", "projected", "references"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.select_segment",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "segment": 0 }),
            invalid_params: |_| json!({ "segment": 0, "clear": true }),
            expect_result_keys: &["segment", "clear"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.constrain",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "kind": "horizontal", "segment": 0 }),
            invalid_params: |_| json!({ "kind": "distance", "value": -5.0 }),
            expect_result_keys: &["count", "status", "dof", "residual"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.plane",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "plane": "yz" }),
            invalid_params: |_| json!({ "plane": "bad" }),
            expect_result_keys: &["plane"],
            result_check: Some(|r| r["plane"] == json!("yz")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.undo_point",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["undone"],
            result_check: Some(|r| r["undone"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.input",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "value": "12, 8", "commit": true }),
            invalid_params: |_| json!({ "value": "= ", "commit": true }),
            expect_result_keys: &["accepted", "value", "commit"],
            result_check: Some(|r| r["accepted"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.solve",
            seed: Empty,
            undo: ReadOnly,
            valid_params: |_| {
                json!({
                    "points": [[0.0, 0.0], [10.0, 1.0], [10.0, 5.0], [0.0, 5.0]],
                    "constraints": [{ "kind": "horizontal", "segment": 0 }]
                })
            },
            invalid_params: |_| json!({ "max_iterations": 0 }),
            expect_result_keys: &["status", "dof", "rank", "residual", "iterations"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.add_spline",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| {
                json!({
                    "control_points": [[0.0, 0.0], [4.0, 6.0], [8.0, 2.0], [12.0, 5.0]],
                    "degree": 3
                })
            },
            invalid_params: |_| json!({ "control_points": [[0.0, 0.0]] }),
            expect_result_keys: &["index", "degree", "control_points", "sampled_points"],
            result_check: Some(|r| r["degree"] == json!(3)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.pattern_linear",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "direction": [1.0, 0.0], "count": 3, "spacing": 10.0 }),
            invalid_params: |_| json!({ "direction": [0.0, 0.0], "count": 3, "spacing": 10.0 }),
            expect_result_keys: &["copies", "total_contours"],
            result_check: Some(|r| r["copies"] == json!(2)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.pattern_circular",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "center": [0.0, 0.0], "count": 4, "angle_degrees": 360.0 }),
            invalid_params: |_| json!({ "center": [0.0, 0.0], "count": 1, "angle_degrees": 360.0 }),
            expect_result_keys: &["copies", "total_contours"],
            result_check: Some(|r| r["copies"] == json!(3)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "sketch.project_edge",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "entity": c.body_id, "edge": 0 }),
            invalid_params: |c| json!({ "entity": c.body_id, "edge": 999 }),
            expect_result_keys: &["entity", "edge", "link"],
            result_check: None,
            needs_allow_paths: false,
        },
        // ---- Design Project Commands ----
        ContractSpec {
            id: "design.open",
            seed: WithDesignProject,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.design_dir.display().to_string(), "trust_builder": true }),
            invalid_params: |c| json!({ "path": c.tmp.path("missing_proj").display().to_string() }),
            expect_result_keys: &["parts", "header", "status", "findings"],
            result_check: Some(|r| r["parts"] == json!(["frame"])),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "design.open_source",
            seed: WithDesignProject,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "part": "frame" }),
            invalid_params: bogus,
            expect_result_keys: &["part", "source"],
            result_check: Some(|r| r["part"] == json!("frame") && r["source"].is_string()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "design.pick",
            seed: WithDesignProject,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "entity": "frame/wall", "index": 0 }),
            invalid_params: |_| json!({ "entity": "frame/missing", "index": 0 }),
            expect_result_keys: &[
                "part",
                "feature",
                "source",
                "statement",
                "parameter",
                "literal",
                "index",
            ],
            result_check: Some(|r| r["part"] == json!("frame")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "design.fixture_project",
            seed: Empty,
            undo: FileIoOrLifecycle,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["parts", "header", "status", "findings"],
            result_check: Some(|r| !r["parts"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "design.edit",
            seed: WithDesignProject,
            undo: DesignUndo,
            valid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "frame",
                    "feature": "wall",
                    "from": "20.0",
                    "to": "24.0"
                })
            },
            invalid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "frame",
                    "feature": "wall",
                    "from": "999.0",
                    "to": "24.0"
                })
            },
            expect_result_keys: &["path", "changed"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "design.append",
            seed: WithDesignProject,
            undo: DesignUndo,
            valid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "frame",
                    "id": "shell_feat",
                    "command": "cadio_model::commands::Command::Shell(cadio_model::commands::ShellParams { id: \"frame/wall\".to_owned(), wall: 1.5, open: Some(\"top\".to_owned()), ..Default::default() })"
                })
            },
            invalid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "missing_part",
                    "id": "x",
                    "command": "noop"
                })
            },
            expect_result_keys: &["path", "changed"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "design.add",
            seed: WithDesignProject,
            undo: DesignUndo,
            valid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "frame",
                    "after": "wall",
                    "statement": "shell",
                    "amount": 1.2
                })
            },
            invalid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "part": "frame",
                    "after": "wall",
                    "statement": "unknown_stmt"
                })
            },
            expect_result_keys: &["path", "changed"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "design.rename",
            seed: WithDesignProject,
            undo: DesignUndo,
            valid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "from": "frame",
                    "to": "chassis"
                })
            },
            invalid_params: |c| {
                json!({
                    "path": c.design_lib.display().to_string(),
                    "from": "nonexistent_ident",
                    "to": "chassis"
                })
            },
            expect_result_keys: &["path", "changed"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: true,
        },
        ContractSpec {
            id: "design.undo",
            seed: WithDesignProject,
            undo: HistoryNav,
            valid_params: empty, // special-cased after design.edit
            invalid_params: bogus,
            expect_result_keys: &["path", "changed"],
            result_check: Some(|r| r["changed"] == json!(true)),
            needs_allow_paths: true,
        },
        // ---- Agent & Plan ----
        ContractSpec {
            id: "agent.stop",
            seed: Empty,
            undo: ChannelOrDispatch,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["listening", "clients", "calls", "journal"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "agent.listen",
            seed: Empty,
            undo: ChannelOrDispatch,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["listening", "clients", "calls", "journal"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "agent.close",
            seed: Empty,
            undo: ChannelOrDispatch,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["listening", "clients", "calls", "journal"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "agent.status",
            seed: Empty,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["listening", "clients", "calls", "journal"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "agent.journal",
            seed: WithAgentJournal,
            undo: ReadOnly,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["entries"],
            result_check: Some(|r| !r["entries"].as_array().unwrap().is_empty()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "plan.run",
            seed: Empty,
            undo: ChannelOrDispatch,
            valid_params: |_| {
                json!({
                    "steps": [
                        { "id": "doc.create_body", "params": { "width": 10.0, "height": 10.0 } },
                        { "id": "observe.document", "params": {} }
                    ],
                    "if_revision": 0
                })
            },
            invalid_params: |_| json!({ "not_a_field": 1 }),
            expect_result_keys: &["ok", "steps", "rolled_back", "document"],
            result_check: Some(|r| r["ok"] == json!(true)),
            needs_allow_paths: false,
        },
        // ---- UI Commands ----
        ContractSpec {
            id: "ui.isolate",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["isolated"],
            result_check: Some(|r| r["isolated"].is_string()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.unisolate",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["isolated"],
            result_check: Some(|r| r["isolated"].is_null()),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.escape",
            seed: PendingBody,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["cancelled", "consumed", "selection"],
            result_check: Some(|r| r["cancelled"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.set_text",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "text": "# cadio-document 2\n" }),
            invalid_params: |_| json!({ "text": 42 }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_text",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_diff",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_bom",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_measure",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_theme",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["theme"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.tab",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "tab": "inspect" }),
            invalid_params: |_| json!({ "tab": "nonexistent_tab" }),
            expect_result_keys: &["tab"],
            result_check: Some(|r| r["tab"] == json!("Inspect")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.toggle_agent",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.drawing_view",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "open": true, "zoom": 1.5, "include_section": true }),
            invalid_params: |_| json!({ "zoom": -1.0 }),
            expect_result_keys: &["open", "zoom", "pan", "view_count"],
            result_check: Some(|r| r["view_count"] == json!(5)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.switcher",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.new_tab",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["active", "count", "title", "dirty", "created"],
            result_check: Some(|r| r["created"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.switch_tab",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "index": 0 }),
            invalid_params: |_| json!({ "index": 99 }),
            expect_result_keys: &["active", "count", "title", "dirty"],
            result_check: Some(|r| r["active"] == json!(0)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.close_tab",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "index": 0 }),
            invalid_params: |_| json!({ "index": 99 }),
            expect_result_keys: &["active", "count", "title", "dirty", "closed"],
            result_check: Some(|r| r["closed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.open_tab",
            seed: WithSavedDoc,
            undo: FileIoOrLifecycle,
            valid_params: |c| json!({ "path": c.saved_doc.display().to_string() }),
            invalid_params: |c| json!({ "path": c.tmp.path("does_not_exist_tab.cadio").display().to_string() }),
            expect_result_keys: &["active", "count", "title", "dirty", "path"],
            result_check: Some(|r| r["dirty"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.palette_run",
            seed: ExtrudedBox,
            undo: ChannelOrDispatch,
            valid_params: |_| json!({ "command": "observe.document" }),
            invalid_params: |_| json!({ "command": "doc.invented" }),
            expect_result_keys: &["result"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.palette",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.picker_query",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "query": "box" }),
            invalid_params: |_| json!({ "query": 123 }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "command": "doc.fillet", "params": { "radius": 1.0 } }),
            invalid_params: |_| json!({ "command": "doc.invented" }),
            expect_result_keys: &["open", "command"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task_param",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "key": "radius", "value": 2.0 }),
            invalid_params: |_| json!({ "key": 42, "value": 2.0 }),
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task_commit",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task_cancel",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task_preview",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "enabled": true }),
            invalid_params: |_| json!({ "enabled": "maybe" }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.task_slot",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "key": "id", "clear": false }),
            invalid_params: |_| json!({ "key": "   ", "clear": false }),
            expect_result_keys: &["open"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.gizmo_mode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "mode": "move" }),
            invalid_params: |_| json!({ "mode": "teleport" }),
            expect_result_keys: &["mode"],
            result_check: Some(|r| r["mode"] == json!("move")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.gizmo_drag",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "handle": "gizmo:width", "delta": 2.5 }),
            invalid_params: |_| json!({ "handle": "", "delta": 2.5 }),
            expect_result_keys: &["handle", "applied"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.gizmo_set",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "handle": "gizmo:width", "value": 25.0 }),
            invalid_params: |_| json!({ "handle": "", "value": 25.0 }),
            expect_result_keys: &["handle", "applied"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.tree_menu",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id }),
            invalid_params: |_| json!({ "id": "missing_body" }),
            expect_result_keys: &["open", "id"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.viewport_menu",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "x": 200.0, "y": 200.0 }),
            invalid_params: |_| json!({ "x": "bad" }),
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.source_hover",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "line": 1 }),
            invalid_params: |_| json!({ "line": 0 }),
            expect_result_keys: &["line", "entities"],
            result_check: Some(|r| r["line"] == json!(1)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.source_mode",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "mode": "rust" }),
            invalid_params: |_| json!({ "mode": "fortran" }),
            expect_result_keys: &["mode", "open"],
            result_check: Some(|r| r["mode"] == json!("rust") && r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.right_dock_split",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "split": true }),
            invalid_params: |_| json!({ "split": "yes" }),
            expect_result_keys: &["split"],
            result_check: Some(|r| r["split"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.metrics_toggle",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "collapsed": true }),
            invalid_params: |_| json!({ "collapsed": "yes" }),
            expect_result_keys: &["collapsed"],
            result_check: Some(|r| r["collapsed"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.provenance_toggle",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "collapsed": false }),
            invalid_params: |_| json!({ "collapsed": "no" }),
            expect_result_keys: &["collapsed"],
            result_check: Some(|r| r["collapsed"] == json!(false)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.rust_edit",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "active": true }),
            invalid_params: |_| json!({ "active": "yes" }),
            expect_result_keys: &["editing"],
            result_check: Some(|r| r["editing"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.jump_source_line",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "line": 3 }),
            invalid_params: |_| json!({ "line": 0 }),
            expect_result_keys: &["line", "open"],
            result_check: Some(|r| r["line"] == json!(3)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.source_scrub",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "line": 5, "nth": 0, "value": 15.0, "commit": false }),
            invalid_params: |_| json!({ "line": 0, "value": 15.0 }),
            expect_result_keys: &["active", "line", "committed"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.source_scrub_cancel",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["cancelled"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.patch_accept",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["applied", "revision"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.patch_reject",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["rejected"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.agent_filter",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "filter": "mutations" }),
            invalid_params: |_| json!({ "filter": "bogus_filter" }),
            expect_result_keys: &["filter"],
            result_check: Some(|r| r["filter"] == json!("mutations")),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.agent_locate",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "target": c.body_id }),
            invalid_params: |_| json!({ "target": "" }),
            expect_result_keys: &["target", "selected"],
            result_check: Some(|r| r["selected"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.agent_undo",
            seed: WithAgentJournal,
            undo: HistoryNav,
            valid_params: |_| json!({ "sequence": 1 }),
            invalid_params: |_| json!({ "sequence": 0 }),
            expect_result_keys: &["sequence", "command", "undone", "revision"],
            result_check: Some(|r| r["undone"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.dismiss_refusal",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["dismissed"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.refusal_recover",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "action": "locate" }),
            invalid_params: |_| json!({ "action": "panic_now" }),
            expect_result_keys: &["action", "applied"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.rebuild_async",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "delay_ms": 0 }),
            invalid_params: |_| json!({ "text": "" }),
            expect_result_keys: &["accepted", "generation", "total", "delay_ms"],
            result_check: Some(|r| r["accepted"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.rebuild_cancel",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["cancelled"],
            result_check: None,
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.picker",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: empty,
            invalid_params: bogus,
            expect_result_keys: &["open"],
            result_check: Some(|r| r["open"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_mirror",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id, "plane": "yz", "offset": 5.0 }),
            invalid_params: |_| json!({ "commit": true, "cancel": true }),
            expect_result_keys: &["active", "plane", "offset", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_pattern",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "definition": c.body_id, "mode": "linear", "count": 3, "spacing": 25.0 }),
            invalid_params: |_| json!({ "count": 1 }),
            expect_result_keys: &["active", "mode", "count", "spacing", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_chamfer",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id, "edges": [0], "distance": 1.0 }),
            invalid_params: |_| json!({ "distance": -2.0 }),
            expect_result_keys: &["active", "distance", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_draft",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id, "faces": [2], "angle_degrees": 5.0 }),
            invalid_params: |_| json!({ "angle_degrees": 80.0 }),
            expect_result_keys: &["active", "angle_degrees", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_loft",
            seed: TwoProfilesLoft,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "sections": [c.body_id, c.second_id] }),
            invalid_params: |_| json!({ "commit": true, "cancel": true }),
            expect_result_keys: &["active", "sections", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.begin_push_pull",
            seed: ExtrudedBox,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.body_id, "mode": "offset", "faces": [0], "distance": 2.0 }),
            invalid_params: |_| json!({ "commit": true, "cancel": true }),
            expect_result_keys: &["active", "mode", "distance", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.config_draft",
            seed: Empty,
            undo: NaUiOrStaging,
            valid_params: |_| json!({ "open": true, "name": "draft_cfg" }),
            invalid_params: |_| json!({ "commit": true, "cancel": true }),
            expect_result_keys: &["active", "name", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.mate_preview",
            seed: WithAssemblyMates,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "id": c.mate_id, "value": 8.0 }),
            invalid_params: |c| json!({ "id": c.mate_id }),
            expect_result_keys: &["id", "active", "committed"],
            result_check: Some(|r| r["active"] == json!(true)),
            needs_allow_paths: false,
        },
        ContractSpec {
            id: "ui.mate_wizard",
            seed: WithAssemblyMates,
            undo: NaUiOrStaging,
            valid_params: |c| json!({ "parent_entity": c.body_id, "parent_face": 0 }),
            invalid_params: |c| json!({ "parent_entity": c.body_id }),
            expect_result_keys: &["active", "step", "committed"],
            result_check: Some(|r| r["active"] == json!(true) && r["step"] == json!(2)),
            needs_allow_paths: false,
        },
    ];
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

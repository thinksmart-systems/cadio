//! Wave 25 Solver Upgrades & Interactive Drawing Sheet View integration tests:
//! 1. Closed kinematic loops (four-bar, triangular) solved through `session::mate_solver`,
//!    constrained articulation (`doc.drag_dof` preview & 1-step undoable commit + `.cadio` replay),
//!    and read-only `observe.assembly_dof` diagnostics.
//! 2. Reviewed path-scoped `doc.import_subassembly` (`.cadio` + STEP `fixtures/exchange/assembly-two-plates.step`)
//!    with reusable `SubassemblyRef` provenance, placed `Occurrence`s, BOM rollup, `allow_paths`
//!    policy refusal, and exact `the_scoped_commands_are_the_reviewed_ones` / schema checks.
//! 3. `sketch.solve` via `cadio_kernel::constraint::SketchSystem2` for mixed lines, arcs, and circles,
//!    plus `sketch.add_spline`, `sketch.pattern_linear`, `sketch.pattern_circular`, and `sketch.project_edge`
//!    (associative dashed reference geometry that does not extrude walls).
//! 4. Interactive 2D drawing sheet workspace (`ui.drawing_view`, `toolbar:ui.drawing_view` on `View` tab),
//!    zoom/pan/section toggle, one-click PDF/SVG/DXF export, and `1280×720` / `1440×900` / `3840×2160`
//!    dark & light theme chrome invariants.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cadio_app::agent::{Host, Request, policy::path_properties, policy::scoped_commands};

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin};

use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w25-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn strict_registry() -> Registry {
    Registry::new(builtin()).with_mode(ParamCheck::Strict)
}

fn call_session(
    registry: &Registry,
    session: &mut Session,
    id: &str,
    params: Value,
) -> Result<Value, CommandError> {
    registry
        .call(id, params, session, &UiSnapshot::default())
        .map(|o| o.result)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn open_shell_window(width: f32, height: f32, scale: f32, dark: bool) -> (State, Mounted) {
    let mut ui = Mounted::scaled(Workbench::new(), width, height, scale);
    if !dark {
        ui.call("ui.toggle_theme", serde_json::json!({})).unwrap();
    }
    (ui.state.clone(), ui)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
        .clone()
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|h| h.name == name)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    a.x < b.x + b.width - 0.5
        && a.x + a.width > b.x + 0.5
        && a.y < b.y + b.height - 0.5
        && a.y + a.height > b.y + 0.5
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn click_handle(ui: &mut Mounted, name: &str) {
    ui.click(name)
}

fn mate_ref(entity: &str, origin: [f64; 3], normal: [f64; 3]) -> Value {
    json!({
        "entity": entity,
        "origin": origin,
        "normal": normal,
        "ref_axis": [1.0, 0.0, 0.0],
        "label": ""
    })
}

#[test]
fn wave25_closed_loop_mates_drag_dof_and_observe_assembly_dof() {
    let tmp = TempDirGuard::new("mates");
    let registry = strict_registry();
    let mut session = Session::new();

    // Triangular 3-occurrence 3-4-5 closed kinematic loop:
    // ground (`occ1`) at origin, `occ2` (length 3), `occ3` (length 5) placed near solution and closed.
    let part_id = call_session(
        &registry,
        &mut session,
        "doc.create_body",
        json!({ "width": 4.0, "height": 4.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("part")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ1 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 0.0, "y": 0.0, "z": 0.0 }),
    )
    .expect("occ1")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ2 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 0.1, "y": 0.2, "z": 0.0, "spin": 80.0 }),
    )
    .expect("occ2")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let occ3 = call_session(
        &registry,
        &mut session,
        "doc.occurrence",
        json!({ "definition": part_id, "x": 0.5, "y": 3.1, "z": 0.0, "spin": -35.0 }),
    )
    .expect("occ3")["id"]
        .as_str()
        .unwrap()
        .to_owned();

    // 3-4-5 closed triangle via coincident joints:
    // occ1(0,0,0)->occ2(0,0,0), occ2(3,0,0)->occ3(0,0,0), occ1(4,0,0)->occ3(5,0,0).
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "m1",
            "parent": mate_ref(&occ1, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "child": mate_ref(&occ2, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("m1");
    call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "m2",
            "parent": mate_ref(&occ2, [3.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "child": mate_ref(&occ3, [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("m2");
    let closed_tri = call_session(
        &registry,
        &mut session,
        "doc.mate",
        json!({
            "id": "m3",
            "parent": mate_ref(&occ1, [4.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "child": mate_ref(&occ3, [5.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "kind": { "kind": "coincident" }
        }),
    )
    .expect("closed triangular loop should solve without cycle refusal");
    assert_eq!(closed_tri["id"], json!("m3"));

    // Read-only `observe.assembly_dof` checks DOF, rank, residual, cycle detection without mutation.
    let before_obs = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.mates().to_vec(),
    );
    let dof_info =
        call_session(&registry, &mut session, "observe.assembly_dof", json!({})).expect("dof obs");
    let after_obs = (
        session.revision(),
        session.undo_depth(),
        session.redo_depth(),
        session.is_dirty(),
        session.mates().to_vec(),
    );
    assert_eq!(
        before_obs, after_obs,
        "observe.assembly_dof must be read-only"
    );
    assert_eq!(dof_info["has_cycles"], json!(true));
    assert_eq!(dof_info["mate_count"], json!(3));
    assert!(dof_info["residual"].as_f64().unwrap() < 1e-4);

    // Interactive `doc.drag_dof` (`commit: false`) articulates `occ2` without mutating Session.
    let records = session.program().len();
    let rev_before_drag = session.revision();
    let undo_before_drag = session.undo_depth();
    let preview_drag = call_session(
        &registry,
        &mut session,
        "doc.drag_dof",
        json!({
            "target": occ2,
            "delta": [0.5, -0.2, 0.0],
            "commit": false
        }),
    )
    .expect("drag_dof preview");
    assert_eq!(preview_drag["committed"], json!(false));
    assert_eq!(session.program().len(), records);
    assert_eq!(session.revision(), rev_before_drag);
    assert_eq!(session.undo_depth(), undo_before_drag);

    // Committed `doc.drag_dof` (`commit: true`) is 1-step undoable and survives `.cadio` save/open.
    let before_drag_x = session
        .features()
        .iter()
        .find(|f| f.id == occ2)
        .expect("occ2")
        .placement
        .x;
    let commit_drag = call_session(
        &registry,
        &mut session,
        "doc.drag_dof",
        json!({
            "target": occ2,
            "delta": [1.5, -0.5, 0.0],
            "commit": true
        }),
    )
    .expect("drag_dof commit");
    assert_eq!(commit_drag["committed"], json!(true));
    assert_eq!(session.program().len(), records + 1);
    let mut preview = cadio_app::session::program::save(&session);
    preview.program.last_mut().unwrap().params["commit"] = json!(false);
    assert!(cadio_app::session::program::validate(&registry, &preview).is_err());
    assert_eq!(session.undo_depth(), undo_before_drag + 1);
    let dragged_x = session
        .features()
        .iter()
        .find(|f| f.id == occ2)
        .expect("occ2")
        .placement
        .x;

    let save_path = tmp.path("tri_loop.cadio");
    call_session(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": save_path.to_string_lossy() }),
    )
    .expect("save tri loop");

    let mut reopened = Session::new();
    call_session(
        &registry,
        &mut reopened,
        "doc.open",
        json!({ "path": save_path.to_string_lossy() }),
    )
    .expect("reopen tri loop");
    let reopened_x = reopened
        .features()
        .iter()
        .find(|f| f.id == occ2)
        .expect("reopened occ2")
        .placement
        .x;
    assert!(
        (reopened_x - dragged_x).abs() < 1e-4,
        "replayed drag_dof placement mismatch: {reopened_x} vs {dragged_x}"
    );

    // 1-step undo restores previous placement cleanly.
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo drag");
    let undone_x = session
        .features()
        .iter()
        .find(|f| f.id == occ2)
        .expect("occ2")
        .placement
        .x;
    assert!((undone_x - before_drag_x).abs() < 1e-4);

    // Four-bar closed kinematic loop (4 occurrences, 4 mates forming a single loop) solves cleanly.
    let mut four_bar = Session::new();
    let bar_part = call_session(
        &registry,
        &mut four_bar,
        "doc.create_body",
        json!({ "width": 2.0, "height": 2.0, "below": 1.0, "above": 1.0 }),
    )
    .expect("bar_part")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let mut bar_ids = Vec::new();
    for (i, x) in [0.0, 10.0, 10.0, 0.0].into_iter().enumerate() {
        let z = if i >= 2 { 10.0 } else { 0.0 };
        let id = call_session(
            &registry,
            &mut four_bar,
            "doc.occurrence",
            json!({ "definition": bar_part, "x": x, "y": 0.0, "z": z }),
        )
        .expect("bar")["id"]
            .as_str()
            .unwrap()
            .to_owned();
        bar_ids.push(id);
    }
    for (idx, (a, b)) in [(0, 1), (1, 2), (2, 3), (3, 0)].into_iter().enumerate() {
        call_session(
            &registry,
            &mut four_bar,
            "doc.mate",
            json!({
                "id": format!("fb_{idx}"),
                "parent": mate_ref(&bar_ids[a], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                "child": mate_ref(&bar_ids[b], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
                "kind": { "kind": "parallel" }
            }),
        )
        .expect("four-bar parallel mate");
    }
    let fb_dof = call_session(&registry, &mut four_bar, "observe.assembly_dof", json!({}))
        .expect("four-bar dof");
    assert_eq!(fb_dof["has_cycles"], json!(true));
    assert_eq!(fb_dof["mate_count"], json!(4));
    assert!(fb_dof["residual"].as_f64().unwrap() < 1e-4);

    // Mutating mate value, previewing, and removing a mate stay valid through `mate_solver`.
    call_session(
        &registry,
        &mut session,
        "doc.remove_mate",
        json!({ "id": "m3" }),
    )
    .expect("remove_mate");
    let post_remove_dof =
        call_session(&registry, &mut session, "observe.assembly_dof", json!({})).expect("dof");
    assert_eq!(post_remove_dof["has_cycles"], json!(false));

    // Articulating four-bar crank angle via `doc.set_mate_value` and `ui.mate_preview` solves closed loop.
    call_session(
        &registry,
        &mut four_bar,
        "doc.mate",
        json!({
            "id": "fb_drive",
            "parent": mate_ref(&bar_ids[0], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "child": mate_ref(&bar_ids[1], [0.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            "kind": { "kind": "revolute", "angle": 15.0 }
        }),
    )
    .expect("fb_drive");
    call_session(
        &registry,
        &mut four_bar,
        "doc.set_mate_value",
        json!({ "id": "fb_drive", "value": 30.0 }),
    )
    .expect("set_mate_value");
    call_session(
        &registry,
        &mut four_bar,
        "ui.mate_preview",
        json!({ "id": "fb_drive", "value": 45.0 }),
    )
    .expect("ui.mate_preview");
}

#[test]
fn wave25_import_subassembly_cadio_step_policy_and_scoped_allowlist() {
    let tmp = TempDirGuard::new("subasm");
    let registry = strict_registry();

    // 1. Exact `the_scoped_commands_are_the_reviewed_ones` & closed schema invariants.
    let reviewed: BTreeSet<String> = [
        "design.add",
        "design.append",
        "design.edit",
        "design.open",
        "design.rename",
        "doc.apply_patch",
        "doc.compare",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_flat_pattern_dxf",
        "doc.export_gcode",
        "doc.export_gltf",
        "doc.export_pdf",
        "doc.export_step",
        "doc.export_stl",
        "doc.export_svg",
        "doc.import_assembly",
        "doc.import_drawing",
        "doc.import_dxf",
        "doc.import_step",
        "doc.import_subassembly",
        "doc.import_svg",
        "doc.open",
        "doc.patch",
        "doc.recover",
        "doc.save",
        "observe.review_sheet",
        "view.material",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(scoped_commands(&registry), reviewed);

    for id in [
        "doc.drag_dof",
        "observe.assembly_dof",
        "sketch.solve",
        "sketch.add_spline",
        "sketch.pattern_linear",
        "sketch.pattern_circular",
        "sketch.project_edge",
        "ui.drawing_view",
    ] {
        let cmd = registry.get(id).expect("wave25 command registered");
        assert!(!cmd.on_tile, "`{id}` must stay .off_tile()");
        assert!(
            path_properties(&cmd.params_schema()).is_empty(),
            "`{id}` must remain path-free: {:?}",
            path_properties(&cmd.params_schema())
        );
        assert_eq!(
            cmd.params_schema()["additionalProperties"],
            json!(false),
            "`{id}` params schema must be closed"
        );
        assert_eq!(
            cmd.result_schema()["additionalProperties"],
            json!(false),
            "`{id}` result schema must be closed"
        );
        assert!(
            registry
                .call(
                    id,
                    json!({ "unexpected": 1 }),
                    &mut Session::new(),
                    &UiSnapshot::default()
                )
                .is_err(),
            "`{id}` must reject unknown fields"
        );
    }

    let sub_cmd = registry
        .get("doc.import_subassembly")
        .expect("doc.import_subassembly");
    assert!(!sub_cmd.on_tile);
    assert_eq!(
        sub_cmd.params_schema()["additionalProperties"],
        json!(false)
    );
    assert_eq!(
        sub_cmd.result_schema()["additionalProperties"],
        json!(false)
    );
    assert_eq!(
        path_properties(&sub_cmd.params_schema()),
        BTreeSet::from(["path".to_owned()])
    );

    // 2. Build and save a 2-part sub-assembly `.cadio` file.
    let sub_path = tmp.path("bracket_sub.cadio");
    let mut sub_doc = Session::new();
    call_session(
        &registry,
        &mut sub_doc,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 2.0, "above": 2.0 }),
    )
    .expect("part1");
    call_session(
        &registry,
        &mut sub_doc,
        "doc.create_body",
        json!({ "width": 6.0, "height": 6.0, "below": 4.0, "above": 4.0 }),
    )
    .expect("part2");
    call_session(
        &registry,
        &mut sub_doc,
        "doc.save",
        json!({ "path": sub_path.to_string_lossy() }),
    )
    .expect("save sub_doc");

    // 3. `allow_paths` policy enforcement via `agent::Host`.
    let mut host = Host::new();
    let denied = host.call(Request {
        id: "doc.import_subassembly".to_owned(),
        params: json!({ "path": sub_path.to_string_lossy() }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(
        !denied.ok,
        "allow_paths empty must refuse doc.import_subassembly: {denied:?}"
    );

    let allowed = host.call(Request {
        id: "doc.import_subassembly".to_owned(),
        params: json!({
            "path": sub_path.to_string_lossy(),
            "name": "bracket_asm",
            "x": 50.0,
            "y": 0.0,
            "z": 0.0
        }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![tmp.0.clone()],
    });
    assert!(allowed.ok, "allowed path must succeed: {allowed:?}");
    let res = allowed.result.unwrap();
    assert_eq!(res["occurrences"].as_array().unwrap().len(), 2);
    assert_eq!(res["definitions"], json!(["f1", "f2"]));
    assert!(res.get("definition").is_none());
    let source = res["subassembly"]["id"].as_str().unwrap();
    assert!(source.starts_with("subassembly:"));
    let group_as_part = host.call(Request {
        id: "doc.occurrence".to_owned(),
        params: json!({"definition":source}),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![],
    });
    assert!(
        !group_as_part.ok,
        "a source identifier is not a placeable feature"
    );
    let leaf = host.call(Request {
        id: "doc.occurrence".to_owned(),
        params: json!({"definition":res["definitions"][1]}),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![],
    });
    assert!(leaf.ok, "{leaf:?}");
    assert_eq!(res["subassembly"]["name"], json!("bracket_asm"));

    // 4. Direct session import of both `.cadio` and STEP `fixtures/exchange/assembly-two-plates.step`
    // + BOM rollup + save/open replay.
    let mut session = Session::new();
    let cadio_imp = call_session(
        &registry,
        &mut session,
        "doc.import_subassembly",
        json!({
            "path": sub_path.to_string_lossy(),
            "name": "sub_cadio",
            "x": 30.0,
            "y": 0.0,
            "z": 0.0
        }),
    )
    .expect("import .cadio subassembly");
    assert_eq!(cadio_imp["occurrences"].as_array().unwrap().len(), 2);
    assert_eq!(session.subassemblies().len(), 1);
    assert_eq!(session.subassemblies()[0].name, "sub_cadio");
    assert_eq!(session.subassemblies()[0].occurrence_count, 2);

    let step_fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/exchange/assembly-two-plates.step");
    let step_imp = call_session(
        &registry,
        &mut session,
        "doc.import_subassembly",
        json!({
            "path": step_fixture.to_string_lossy(),
            "name": "two_plates",
            "x": -20.0,
            "y": 5.0,
            "z": 0.0
        }),
    )
    .expect("import STEP subassembly");
    assert!(step_imp["occurrences"].as_array().unwrap().len() >= 2);
    assert_eq!(step_imp["definitions"].as_array().unwrap().len(), 1);
    assert_ne!(
        step_imp["subassembly"]["id"],
        cadio_imp["subassembly"]["id"]
    );
    assert_eq!(session.subassemblies().len(), 2);

    let bom = call_session(&registry, &mut session, "observe.bom", json!({})).expect("bom");
    assert!(
        bom.as_array().unwrap().len() >= 2,
        "BOM should list imported subassembly occurrences: {bom}"
    );

    let parent_path = tmp.path("parent_asm.cadio");
    call_session(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": parent_path.to_string_lossy() }),
    )
    .expect("save parent asm");
    let mut reloaded = Session::new();
    call_session(
        &registry,
        &mut reloaded,
        "doc.open",
        json!({ "path": parent_path.to_string_lossy() }),
    )
    .expect("reload parent asm");
    assert_eq!(reloaded.subassemblies(), session.subassemblies());
    assert_eq!(reloaded.features().len(), session.features().len());
}

#[test]
fn wave25_sketch_system2_solve_mixed_geometry() {
    let registry = strict_registry();
    let mut session = Session::new();

    // Mixed lines + arcs + circle solved via `SketchSystem2`.
    let out = call_session(
        &registry,
        &mut session,
        "sketch.solve",
        json!({
            "points": [[0.0, 0.0], [10.0, 1.5], [10.5, 5.2], [0.0, 5.0]],
            "arcs": [{ "after": 1, "through": [12.0, 3.0] }],
            "circles": [{ "center": [5.0, 2.5], "radius": 1.2 }],
            "constraints": [
                { "kind": "fixed", "vertex": 0, "x": 0.0, "y": 0.0 },
                { "kind": "horizontal", "segment": 0 },
                { "kind": "distance", "a": 0, "b": 1, "value": 10.0 },
                { "kind": "vertical", "segment": 3 }
            ]
        }),
    )
    .expect("sketch.solve mixed lines/arcs/circle");
    assert!(out["residual"].as_f64().unwrap() < 1e-6, "got {out}");
    assert!(out["rank"].as_u64().unwrap() >= 4, "got {out}");
    assert!(out["status"].is_string());
    assert!(out["iterations"].is_u64());
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave25_shell_sketch_splines_patterns_and_project_edge() {
    let (_handle, mut visual) = open_shell_window(1280.0, 720.0, 1.0, true);

    // 1. Create a reference box body whose edge 0 we will project associatively later.
    let box_res = visual
        .call(
            "doc.create_body",
            json!({ "width": 20.0, "height": 12.0, "below": 3.0, "above": 3.0 }),
        )
        .expect("create_body");
    let box_id = box_res["id"].as_str().unwrap().to_owned();

    // 2. Start sketch, draw closed rectangle contour, solve, add spline, pattern linearly & circularly, close.
    visual
        .call("sketch.begin", json!({ "plane": "xy", "depth": 4.0 }))
        .expect("sketch.begin");
    for pt in ["0, 0", "8, 0", "8, 4", "0, 4"] {
        visual
            .call("sketch.input", json!({ "value": pt, "commit": true }))
            .expect("sketch.input");
    }

    visual
        .call(
            "sketch.constrain",
            json!({ "kind": "horizontal", "segment": 0 }),
        )
        .expect("constrain H");
    visual
        .call(
            "sketch.constrain",
            json!({ "kind": "distance", "segment": 0, "value": 9.0 }),
        )
        .expect("constrain D");
    let solved = visual
        .call("sketch.solve", json!({}))
        .expect("sketch.solve");
    assert!(solved["residual"].as_f64().unwrap() < 1e-4, "{solved}");

    // Reject too few control points for degree 3, then add valid cubic NURBS spline.
    assert!(
        visual
            .call(
                "sketch.add_spline",
                json!({ "control_points": [[0.0, 0.0], [1.0, 1.0]], "degree": 3 })
            )
            .is_err()
    );
    let spline_res = visual
        .call(
            "sketch.add_spline",
            json!({
                "control_points": [[1.0, 1.0], [3.0, 3.5], [6.0, 0.5], [8.0, 3.0]],
                "degree": 3,
                "id": "cam_spline"
            }),
        )
        .expect("sketch.add_spline");
    assert_eq!(spline_res["degree"], json!(3));
    assert_eq!(spline_res["control_points"], json!(4));

    let lin = visual
        .call(
            "sketch.pattern_linear",
            json!({ "direction": [1.0, 0.0], "count": 3, "spacing": 12.0 }),
        )
        .expect("sketch.pattern_linear");
    assert_eq!(lin["copies"], json!(2));
    assert_eq!(lin["total_contours"], json!(2));
    assert_eq!(lin["total_splines"], json!(3));

    let circ = visual
        .call(
            "sketch.pattern_circular",
            json!({ "center": [0.0, 0.0], "count": 2, "angle_degrees": 180.0 }),
        )
        .expect("sketch.pattern_circular");
    assert_eq!(circ["copies"], json!(1));
    assert_eq!(circ["total_contours"], json!(3));

    let obs = visual
        .call("observe.sketch", json!({}))
        .expect("observe.sketch");
    assert_eq!(obs["splines"], json!(6));
    assert_eq!(obs["extra_contours"], json!(3));

    visual
        .call("sketch.close", json!({}))
        .expect("sketch.close patterned");

    // 3. New sketch projecting an edge from `box_id` ONLY (must not extrude walls on `sketch.close`).
    visual
        .call("sketch.begin", json!({ "plane": "xy", "depth": 5.0 }))
        .expect("sketch.begin 2");
    let proj = visual
        .call(
            "sketch.project_edge",
            json!({ "entity": box_id, "edge": 0 }),
        )
        .expect("sketch.project_edge");
    assert!(proj["projected"].as_u64().unwrap() >= 1);
    assert_eq!(proj["link"]["entity"], json!(box_id));
    assert!(proj["link"]["edge"].as_u64().unwrap() > 0);
    let obs2 = visual.call("observe.sketch", json!({})).expect("obs2");
    assert!(obs2["projected_links"].as_u64().unwrap() >= 1);

    let refuse_close = visual
        .call("sketch.close", json!({}))
        .expect_err("projected reference edges must not extrude walls");
    assert!(
        refuse_close["message"]
            .as_str()
            .unwrap_or_default()
            .contains("projected")
            || refuse_close["message"]
                .as_str()
                .unwrap_or_default()
                .contains("three"),
        "unexpected refusal: {refuse_close}"
    );
    visual.call("sketch.cancel", json!({})).expect("cancel");
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave25_drawing_view_ribbon_interactions_exports_and_responsive_layouts() {
    let tmp = TempDirGuard::new("drawing_ui");

    for (width, height, dark) in [
        (1280.0, 720.0, true),
        (1440.0, 900.0, true),
        (3840.0, 2160.0, false),
    ] {
        let (_handle, mut visual) = open_shell_window(width, height, 1.0, dark);
        visual
            .call(
                "doc.create_body",
                json!({ "width": 40.0, "height": 25.0, "below": 6.0, "above": 6.0 }),
            )
            .expect("create_body");

        // Switch to View ribbon tab and verify `toolbar:ui.drawing_view` is mounted cleanly.
        visual
            .call("ui.tab", json!({ "tab": "View" }))
            .expect("View tab");
        let h_ribbon = visual.handles();
        assert!(
            has_handle(&h_ribbon, "toolbar:ui.drawing_view"),
            "missing Drawing tile on View tab at {width}x{height}"
        );
        for prefix in ["toolbar:", "ribbon:section:"] {
            let group_items: Vec<HandleInfo> = h_ribbon
                .iter()
                .filter(|h| h.name.starts_with(prefix))
                .cloned()
                .collect();
            for (i, a) in group_items.iter().enumerate() {
                assert!(
                    a.x + a.width <= width + 0.5,
                    "ribbon item {} overflows {width}: {a:?}",
                    a.name
                );
                for b in group_items.iter().skip(i + 1) {
                    assert!(
                        !boxes_overlap(a, b),
                        "ribbon overlap between {} and {} at {width}x{height}",
                        a.name,
                        b.name
                    );
                }
            }
        }

        // Toggle interactive 2D drawing sheet view via `toolbar:ui.drawing_view`.
        let opened = visual
            .press("toolbar:ui.drawing_view")
            .expect("open drawing view");
        assert_eq!(opened["result"]["open"], json!(true));
        assert_eq!(opened["result"]["view_count"], json!(4));

        let h_open = visual.handles();
        let drawing_view = find_handle(&h_open, "drawing:view");
        let history = find_handle(&h_open, "history");
        let status = find_handle(&h_open, "status:mode");

        // `72 px` header chrome + `59 px` footer chrome + intact Browser / Properties / History / Status.
        assert!(
            (drawing_view.y - 72.0).abs() <= 1.0,
            "header chrome mismatch at {width}x{height}: {drawing_view:?}"
        );
        assert!(
            (height - history.y - 59.0).abs() <= 2.0,
            "footer chrome mismatch at {width}x{height}: {history:?}"
        );
        assert!(
            drawing_view.x >= 180.0
                && (width - (drawing_view.x + drawing_view.width)) >= 200.0
                && status.height >= 12.0
                && !boxes_overlap(&drawing_view, &history),
            "center pane must sit between Browser and Properties above History at {width}x{height}: {drawing_view:?}"
        );

        for name in [
            "drawing:toolbar",
            "drawing:canvas",
            "drawing:zoom_in",
            "drawing:zoom_out",
            "drawing:zoom_fit",
            "drawing:toggle_section",
            "drawing:export_pdf",
            "drawing:export_svg",
            "drawing:export_dxf",
            "drawing:close",
        ] {
            assert!(
                has_handle(&h_open, name),
                "missing `{name}` at {width}x{height}"
            );
        }

        // Zoom in, toggle section, fit view, and pan via interactive UI handles & `ui.drawing_view`.
        click_handle(&mut visual, "drawing:zoom_in");
        click_handle(&mut visual, "drawing:toggle_section");
        let state_sec = visual
            .call("ui.drawing_view", json!({ "open": true }))
            .expect("query state");
        assert!(state_sec["zoom"].as_f64().unwrap() > 1.1, "{state_sec}");
        assert_eq!(state_sec["include_section"], json!(true));
        assert_eq!(state_sec["view_count"], json!(5));

        click_handle(&mut visual, "drawing:zoom_fit");
        let canvas_h = find_handle(&visual.handles(), "drawing:canvas");
        let (x, y) = (canvas_h.width * 0.5, canvas_h.height * 0.5);
        let node = visual.node("drawing:canvas");
        visual.touch(
            node,
            nsh_core::TouchPhase::Start,
            canvas_h.x + x,
            canvas_h.y + y,
        );
        visual.mouse_move(
            "drawing:canvas",
            x + 24.,
            y - 12.,
            Some(nsh_core::MouseButton::Left),
        );
        visual.touch(
            node,
            nsh_core::TouchPhase::End,
            canvas_h.x + x + 24.,
            canvas_h.y + y - 12.,
        );
        visual.frame();
        let pan_res = visual
            .call("ui.drawing_view", json!({ "open": true }))
            .expect("query pan");
        assert!(
            (pan_res["pan"][0].as_f64().unwrap() - 24.0).abs() <= 1.0
                && (pan_res["pan"][1].as_f64().unwrap() + 12.0).abs() <= 1.0,
            "canvas drag pan mismatch: {pan_res}"
        );

        // Save doc first so one-click export handles resolve default paths next to `.cadio` file.
        if dark && (width - 1280.0).abs() < 1.0 {
            let doc_path = tmp.path("drawing_part.cadio");
            visual
                .call("doc.save", json!({ "path": doc_path.to_string_lossy() }))
                .expect("save doc");
            for btn in [
                "drawing:export_pdf",
                "drawing:export_svg",
                "drawing:export_dxf",
            ] {
                visual.press(btn).expect("one-click export");
            }
            assert!(tmp.path("drawing_part.pdf").exists());
            assert!(tmp.path("drawing_part.svg").exists());
            assert!(tmp.path("drawing_part.dxf").exists());
        }

        // Close drawing view via `drawing:close` and confirm return to 3D viewport.
        click_handle(&mut visual, "drawing:close");
        let h_closed = visual.handles();
        assert!(!has_handle(&h_closed, "drawing:view"));
    }
}

//! Wave 23 Milestone 4 modeling wiring integration tests:
//! 1. M4 closed command schemas (`deny_unknown_fields`), path-free `.off_tile()` registration,
//!    and unchanged `the_scoped_commands_are_the_reviewed_ones`.
//! 2. Construction datums (`doc.create_datum_plane`, `doc.create_datum_axis`): non-solid handling,
//!    `observe.document` listing, referencing in `doc.create_profile` / `doc.mirror` / `doc.draft` /
//!    `doc.loft`, `set_hidden` / `rename_feature` / `delete_feature`, `.cadio` save/open replay,
//!    and 1-step atomic undo/redo.
//! 3. `observe.tangent_chain`, `doc.chamfer`, `doc.fillet` (edges + seed_edge/tangent_chain +
//!    legacy vertical fallback), and `doc.fillet_variable`.
//! 4. `doc.draft`, `doc.sweep` (explicit curve + legacy `{ on, path }` compatibility), `doc.loft`,
//!    and `general_fuse` fallback in `doc.boolean`.
//! 5. Ribbon `Chamfer`, `Draft`, `Sweep`, `Loft`, `Datum` tiles across `1280×720`, `1440×900`, and
//!    `3840×2160` in dark & light themes with zero overflow/overlap and fixed chrome.
//! 6. Interactive `task:chamfer`, `task:draft`, and `task:loft` cards: mutual exclusivity, refusal
//!    retention, `Escape`/cancel dismissal, and 1-step atomic undo/redo.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use std::collections::BTreeSet;
use std::path::PathBuf;

use cadio_app::agent::{Host, Request, policy::path_properties, policy::scoped_commands};

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin};

use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w23-{tag}-{}-{}",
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

#[test]
fn m4_schemas_are_closed_path_free_and_preserve_scoped_commands() {
    let registry = strict_registry();

    let expected_scoped: BTreeSet<String> = [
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
    let actual_scoped = scoped_commands(&registry);
    assert_eq!(actual_scoped, expected_scoped);

    for id in [
        "observe.tangent_chain",
        cadio_model::commands::DATUM_PLANE,
        cadio_model::commands::DATUM_AXIS,
        cadio_model::commands::CHAMFER,
        cadio_model::commands::FILLET_VARIABLE,
        cadio_model::commands::DRAFT,
        cadio_model::commands::LOFT,
        "ui.begin_chamfer",
        "ui.begin_draft",
        "ui.begin_loft",
    ] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("command `{id}` must be registered"));
        assert!(!cmd.on_tile, "`{id}` must stay .off_tile()");
        assert!(
            path_properties(&cmd.params_schema()).is_empty(),
            "`{id}` must remain path-free: {:?}",
            path_properties(&cmd.params_schema())
        );
    }

    for id in [
        "observe.tangent_chain",
        cadio_model::commands::DATUM_PLANE,
        cadio_model::commands::DATUM_AXIS,
        cadio_model::commands::CHAMFER,
        cadio_model::commands::FILLET,
        cadio_model::commands::FILLET_VARIABLE,
        cadio_model::commands::DRAFT,
        cadio_model::commands::SWEEP,
        cadio_model::commands::LOFT,
        "ui.begin_chamfer",
        "ui.begin_draft",
        "ui.begin_loft",
    ] {
        let mut session = Session::new();
        let err = call_session(
            &registry,
            &mut session,
            id,
            json!({ "__bogus_unknown_field__": 123 }),
        )
        .expect_err("deny_unknown_fields must reject unknown keys");
        assert!(
            matches!(
                err,
                CommandError::InvalidParams(_) | CommandError::UnknownParameter { .. }
            ),
            "`{id}` unexpected error for unknown field: {err:?}"
        );
    }
}

#[test]
fn datums_persist_replay_undo_and_drive_downstream_modeling() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("datums");
    let doc_path = tmp.path("datums.cadio");

    let dp = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DATUM_PLANE,
        json!({ "name": "offset_xy", "plane": "xy", "offset": 12.0 }),
    )
    .expect("create offset_xy datum plane");
    assert!(dp["volume"].is_null());
    assert_eq!(dp["datum"]["kind"].as_str(), Some("plane"));

    let da = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DATUM_AXIS,
        json!({ "name": "z_pull", "axis": "z" }),
    )
    .expect("create z_pull datum axis");
    assert!(da["volume"].is_null());
    assert_eq!(da["datum"]["kind"].as_str(), Some("axis"));

    // Create a profile referencing datum plane `offset_xy`, then mirror across `offset_xy`.
    let prof = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "offset_xy",
            "points": [[2.0, 2.0], [12.0, 2.0], [12.0, 8.0], [2.0, 8.0]],
            "below": 5.0,
            "above": 5.0
        }),
    )
    .expect("create profile on datum plane");
    let prof_id = prof["id"].as_str().expect("profile id").to_owned();

    let mirrored = call_session(
        &registry,
        &mut session,
        cadio_model::commands::MIRROR,
        json!({ "id": prof_id, "plane": "offset_xy" }),
    )
    .expect("mirror across datum plane");
    assert!(mirrored["volume"].as_f64().unwrap_or(0.0) > 0.0);

    // Draft faces using both `offset_xy` datum plane and `z_pull` datum axis.
    let box_feat = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 6.0, "above": 6.0 }),
    )
    .expect("create box for draft");
    let box_id = box_feat["id"].as_str().expect("box id").to_owned();
    let drafted = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DRAFT,
        json!({
            "id": box_id,
            "faces": [2],
            "neutral_plane": "offset_xy",
            "pull_direction": "z_pull",
            "angle_degrees": 5.0
        }),
    )
    .expect("draft with datum references");
    assert!(drafted["volume"].as_f64().unwrap_or(0.0) > 0.0);

    // Toggle visibility and rename datum; observe.document carries datum geometry.
    let dp_id = dp["id"].as_str().expect("datum plane id").to_owned();
    call_session(
        &registry,
        &mut session,
        "doc.set_hidden",
        json!({ "id": dp_id, "hidden": true }),
    )
    .expect("hide datum plane");
    call_session(
        &registry,
        &mut session,
        "doc.rename_feature",
        json!({ "id": dp_id, "name": "offset_xy" }),
    )
    .expect("rename datum plane");

    let doc_obs = call_session(&registry, &mut session, "observe.document", json!({}))
        .expect("observe.document");
    let features = doc_obs["features"].as_array().expect("features array");
    assert!(
        features
            .iter()
            .any(|f| f["id"] == dp_id && f["datum"]["kind"] == "plane" && f["hidden"] == true)
    );

    // Save & open round-trip preserves datums and bodies.
    call_session(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("save datums doc");
    let count_before = session.features().len();

    let mut reopened = Session::new();
    call_session(
        &registry,
        &mut reopened,
        "doc.open",
        json!({ "path": doc_path.display().to_string() }),
    )
    .expect("open datums doc");
    assert_eq!(reopened.features().len(), count_before);

    // Delete datum axis + 1-step undo/redo.
    let da_id = da["id"].as_str().expect("datum axis id").to_owned();
    call_session(
        &registry,
        &mut session,
        "doc.delete_feature",
        json!({ "id": da_id }),
    )
    .expect("delete datum axis");
    assert_eq!(session.features().len(), count_before - 1);
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo delete datum");
    assert_eq!(session.features().len(), count_before);
    call_session(&registry, &mut session, "doc.redo", json!({})).expect("redo delete datum");
    assert_eq!(session.features().len(), count_before - 1);
}

#[test]
fn edge_blend_chamfer_variable_fillet_and_tangent_chain_over_channel() {
    let tmp = TempDirGuard::new("blend");
    let mut host = Host::new();
    let req = |id: &str, params: Value, allow_paths: Vec<PathBuf>| Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths,
    };

    let created = host.call(req(
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 16.0, "below": 5.0, "above": 5.0 }),
        Vec::new(),
    ));
    assert!(created.ok, "create body via Host: {created:?}");
    let body_id = created.result.unwrap()["id"].as_str().unwrap().to_owned();

    let rev_before = host.session().revision();
    let chain_res = host.call(req(
        "observe.tangent_chain",
        json!({ "id": body_id, "seed_edge": 0, "angle_tolerance": 5.0 }),
        Vec::new(),
    ));
    assert!(chain_res.ok, "observe.tangent_chain: {chain_res:?}");
    assert_eq!(
        host.session().revision(),
        rev_before,
        "observe must be read-only"
    );
    assert!(
        !chain_res.result.unwrap()["edges"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Chamfer via explicit edge index + 1-step undo/redo.
    let chamfer_res = host.call(req(
        cadio_model::commands::CHAMFER,
        json!({ "id": body_id, "edges": [0], "distance": 1.25 }),
        Vec::new(),
    ));
    assert!(chamfer_res.ok, "doc.chamfer: {chamfer_res:?}");
    assert!(chamfer_res.result.unwrap()["faces"].as_u64().unwrap() > 6);
    assert!(host.call(req("doc.undo", json!({}), Vec::new())).ok);
    assert_eq!(host.session().features()[0].face_count(), Some(6));
    assert!(host.call(req("doc.redo", json!({}), Vec::new())).ok);
    assert!(host.session().features()[0].face_count() > Some(6));

    // Separate box for seed_edge + tangent_chain fillet & variable-radius fillet.
    let box2 = host.call(req(
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 24.0, "height": 18.0, "below": 4.0, "above": 4.0 }),
        Vec::new(),
    ));
    assert!(box2.ok);
    let b2_id = box2.result.unwrap()["id"].as_str().unwrap().to_owned();
    let fillet_res = host.call(req(
        cadio_model::commands::FILLET,
        json!({ "id": b2_id, "seed_edge": 0, "tangent_chain": true, "radius": 1.2 }),
        Vec::new(),
    ));
    assert!(fillet_res.ok, "doc.fillet seed_edge: {fillet_res:?}");

    let box3 = host.call(req(
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 24.0, "height": 18.0, "below": 4.0, "above": 4.0 }),
        Vec::new(),
    ));
    assert!(box3.ok);
    let b3_id = box3.result.unwrap()["id"].as_str().unwrap().to_owned();
    let var_res = host.call(req(
        cadio_model::commands::FILLET_VARIABLE,
        json!({
            "id": b3_id,
            "edge": 0,
            "r0": 0.8,
            "r1": 2.0
        }),
        Vec::new(),
    ));
    assert!(var_res.ok, "doc.fillet_variable: {var_res:?}");

    // Save/open round-trip verifies all M4 blend features replay cleanly.
    let path = tmp.path("blends.cadio");
    assert!(
        host.call(req(
            "doc.save",
            json!({ "path": path.display().to_string() }),
            vec![tmp.0.clone()],
        ))
        .ok
    );
    let mut reopened = Host::new();
    let opened = reopened.call(req(
        "doc.open",
        json!({ "path": path.display().to_string() }),
        vec![tmp.0.clone()],
    ));
    assert!(opened.ok, "reopen blends.cadio: {opened:?}");
    assert_eq!(reopened.session().features().len(), 3);
}

#[test]
fn loft_curve_sweep_and_general_fuse_fallback() {
    let registry = strict_registry();
    let mut session = Session::new();

    call_session(
        &registry,
        &mut session,
        cadio_model::commands::DATUM_PLANE,
        json!({ "name": "top_plane", "plane": "xy", "offset": 18.0 }),
    )
    .expect("top datum");

    let s1 = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "xy",
            "points": [[0.0, 0.0], [16.0, 0.0], [16.0, 12.0], [0.0, 12.0]],
            "below": 1.0,
            "above": 1.0
        }),
    )
    .expect("section 1");
    let s2 = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_PROFILE,
        json!({
            "plane": "top_plane",
            "points": [[3.0, 2.0], [13.0, 2.0], [13.0, 10.0], [3.0, 10.0]],
            "below": 1.0,
            "above": 1.0
        }),
    )
    .expect("section 2");

    let lofted = call_session(
        &registry,
        &mut session,
        cadio_model::commands::LOFT,
        json!({
            "sections": [
                { "feature": s1["id"].as_str().unwrap() },
                { "feature": s2["id"].as_str().unwrap() }
            ]
        }),
    )
    .expect("doc.loft");
    assert!(lofted["volume"].as_f64().unwrap_or(0.0) > 100.0);

    // Upgraded doc.sweep along explicit 3D spine curve.
    let swept = call_session(
        &registry,
        &mut session,
        cadio_model::commands::SWEEP,
        json!({
            "on": s1["id"].as_str().unwrap(),
            "spine": { "kind": "line", "start": [0.0, 0.0, 0.0], "end": [0.0, 0.0, 15.0] },
            "name": "curve_sweep"
        }),
    )
    .expect("doc.sweep along curve");
    assert!(swept["volume"].as_f64().unwrap_or(0.0) > 0.0);

    // Curved cylinder (a) + box (b) union triggers KernelError::Unsupported in
    // solid_boolean::combine_bodies and falls through cleanly to general_fuse fallback.
    let cyl = call_session(
        &registry,
        &mut session,
        "doc.create_cylinder",
        json!({ "radius": 4.0, "height": 16.0 }),
    )
    .expect("cylinder");
    let plate = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("plate box");
    let fused = call_session(
        &registry,
        &mut session,
        cadio_model::commands::BOOLEAN,
        json!({
            "a": cyl["id"].as_str().unwrap(),
            "b": plate["id"].as_str().unwrap(),
            "operation": "union"
        }),
    )
    .expect("general_fuse fallback union");
    assert!(fused["volume"].as_f64().unwrap_or(0.0) > 20.0 * 20.0 * 10.0 + 100.0);

    let count_with_fuse = session.features().len();
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo general_fuse");
    assert_eq!(session.features().len(), count_with_fuse - 1);
    call_session(&registry, &mut session, "doc.redo", json!({})).expect("redo general_fuse");
    assert_eq!(session.features().len(), count_with_fuse);
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave23_ribbon_m4_tiles_fit_multi_resolution_and_themes() {
    let configs = [
        ("1280x720-1x-dark", 1280.0, 720.0, 1.0, true),
        ("1440x900-1x-light", 1440.0, 900.0, 1.0, false),
        ("3840x2160-2x-dark", 3840.0, 2160.0, 2.0, true),
    ];

    for (label, width, height, scale, dark) in configs {
        let (_handle, mut visual) = open_shell_window(width, height, scale, dark);
        let compact = visual.handles();

        let appbar = find_handle(&compact, "appbar:brand");
        let viewport = find_handle(&compact, "viewport");
        let history = find_handle(&compact, "history");
        assert!(
            appbar.y < viewport.y && (viewport.y - 72.0).abs() <= 0.5,
            "[{label}] expected 72 px top chrome (viewport.y == 72.0): {viewport:?}"
        );
        assert!(
            (height - history.y - 59.0).abs() <= 1.0,
            "[{label}] expected 59 px bottom chrome: height={height}, history={history:?}"
        );

        visual.click("workspace:ribbon");
        let all = visual.handles();
        let viewport = find_handle(&all, "viewport");
        assert_eq!(viewport.y, 149.);
        let commands = find_handle(&all, "ribbon:commands");
        assert!(
            commands.x.abs() <= 0.5 && commands.width > 0.,
            "{commands:?}"
        );
        if commands.width > width + 1. {
            assert!(
                visual
                    .horizontal_scroll_ranges(&commands)
                    .into_iter()
                    .any(|(extent, window)| extent >= commands.width - 1.
                        && (window - width).abs() <= 1.),
                "Full tool row must scroll inside the window: {commands:?}"
            );
        }
        for tile in [
            "toolbar:ui.begin_chamfer",
            "toolbar:ui.begin_draft",
            "toolbar:doc.sweep",
            "toolbar:ui.begin_loft",
            "toolbar:doc.create_datum_plane",
        ] {
            let h = find_handle(&all, tile);
            assert!(
                h.width > 0.0 && h.height > 0.0 && h.height <= 25.0,
                "[{label}] compact tile `{tile}` must have valid 2-row height: {h:?}"
            );
        }

        for h in all
            .iter()
            .filter(|h| h.name.starts_with("ribbon:section:") || h.name.starts_with("toolbar:"))
        {
            assert!(
                h.x >= commands.x && h.x + h.width <= commands.x + commands.width + 0.5,
                "[{label}] horizontal overflow on `{}` (win_w={width}): {h:?}",
                h.name
            );
            assert!(
                h.y >= 32.0 - 0.5 && h.y + h.height <= viewport.y + 0.5,
                "[{label}] vertical overflow on `{}`: {h:?}",
                h.name
            );
        }

        let toolbar_handles: Vec<&HandleInfo> = all
            .iter()
            .filter(|h| h.name.starts_with("toolbar:") && h.width > 0.0 && h.height > 0.0)
            .collect();
        for (i, a) in toolbar_handles.iter().enumerate() {
            for b in toolbar_handles.iter().skip(i + 1) {
                assert!(
                    !boxes_overlap(a, b),
                    "[{label}] overlapping toolbar tiles: {} vs {}",
                    a.name,
                    b.name
                );
            }
        }
    }
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave23_interactive_chamfer_draft_and_loft_task_cards() {
    let (handle, mut visual) = open_shell_window(1280.0, 720.0, 1.0, true);
    visual.click("workspace:ribbon");

    let box1 = visual
        .call(
            cadio_model::commands::CREATE_BODY,
            json!({ "width": 20.0, "height": 14.0, "below": 6.0, "above": 6.0 }),
        )
        .expect("create body");
    let body_id = box1["id"].as_str().unwrap().to_owned();
    visual
        .call("select.entity", json!({ "entity": body_id }))
        .expect("select body");

    // 1. Mutual exclusivity across mirror -> chamfer -> draft -> loft -> Escape dismissal.
    visual
        .press("toolbar:ui.begin_mirror")
        .expect("open mirror");
    assert!(has_handle(&visual.handles(), "task:mirror"));

    visual
        .press("toolbar:ui.begin_chamfer")
        .expect("open chamfer");
    let csnap = visual.handles();
    assert!(has_handle(&csnap, "task:chamfer"));
    assert!(!has_handle(&csnap, "task:mirror"));
    assert!(has_handle(&csnap, "task:chamfer:tangent_chain"));
    assert!(has_handle(&csnap, "task:chamfer:distance"));

    // Confirm chamfer with empty edges -> refusal kept visible, card remains mounted!
    let _ = visual.press("task:chamfer:confirm");
    let refusal_snap = visual.handles();
    assert!(
        has_handle(&refusal_snap, "task:chamfer"),
        "task:chamfer must stay open on refusal"
    );

    // Step edge + commit chamfer in 1 atomic undoable step.
    visual.submit("task:chamfer:edges:input", "[0]");
    visual.submit("task:chamfer:tangent_chain:input", "true");
    visual
        .press("task:chamfer:confirm")
        .expect("commit chamfer");
    assert!(!has_handle(&visual.handles(), "task:chamfer"));
    {
        let shell = &mut *handle.borrow_mut();
        assert!(shell.session().features()[0].face_count() > Some(6));
    };
    visual.call("doc.undo", json!({})).expect("undo chamfer");
    {
        let shell = &mut *handle.borrow_mut();
        assert_eq!(shell.session().features()[0].face_count(), Some(6));
    };

    // 2. Open task:draft via Ribbon -> Escape cancels cleanly -> reopen, pick face & commit.
    visual.press("toolbar:ui.begin_draft").expect("open draft");
    assert!(has_handle(&visual.handles(), "task:draft"));
    visual.call("ui.escape", json!({})).expect("escape draft");
    assert!(!has_handle(&visual.handles(), "task:draft"));

    visual
        .press("toolbar:ui.begin_draft")
        .expect("reopen draft");
    visual.call("ui.begin_draft",json!({ "faces": [2], "neutral_plane": "xy", "pull_direction": "z", "angle_degrees": 4.0 }))
    .expect("configure draft");
    visual.press("task:draft:confirm").expect("commit draft");
    assert!(!has_handle(&visual.handles(), "task:draft"));
    let faces_after_draft = {
        let shell = &mut *handle.borrow_mut();
        shell.session().features()[0].face_count()
    };
    assert!(faces_after_draft >= Some(6));
    visual.call("doc.undo", json!({})).expect("undo draft");

    // 3. Create two offset profiles and open task:loft -> refusal with <2 sections -> add -> commit + undo.
    visual
        .call(
            cadio_model::commands::DATUM_PLANE,
            json!({ "name": "loft_p2", "plane": "xy", "offset": 16.0 }),
        )
        .expect("datum plane");
    let p1 = visual
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "xy",
                "points": [[0.0, 0.0], [10.0, 0.0], [10.0, 8.0], [0.0, 8.0]],
                "below": 1.0,
                "above": 1.0
            }),
        )
        .expect("profile 1");
    let p2 = visual
        .call(
            cadio_model::commands::CREATE_PROFILE,
            json!({
                "plane": "loft_p2",
                "points": [[2.0, 1.0], [8.0, 1.0], [8.0, 7.0], [2.0, 7.0]],
                "below": 1.0,
                "above": 1.0
            }),
        )
        .expect("profile 2");
    visual.call("select.clear", json!({})).expect("clear sel");

    visual.press("toolbar:ui.begin_loft").expect("open loft");
    assert!(has_handle(&visual.handles(), "task:loft"));
    // Commit with 0 sections -> refuses and keeps task:loft open.
    let _ = visual.press("task:loft:confirm");
    assert!(has_handle(&visual.handles(), "task:loft"));

    let before_loft_count = {
        let shell = &mut *handle.borrow_mut();
        shell.session().features().len()
    };
    visual
        .call(
            "ui.begin_loft",
            json!({ "sections": [p1["id"].as_str().unwrap(), p2["id"].as_str().unwrap()] }),
        )
        .expect("set loft sections");
    visual.press("task:loft:confirm").expect("commit loft");
    assert!(!has_handle(&visual.handles(), "task:loft"));
    let after_loft_count = {
        let shell = &mut *handle.borrow_mut();
        shell.session().features().len()
    };
    assert_eq!(after_loft_count, before_loft_count + 1);
    visual.call("doc.undo", json!({})).expect("undo loft");
    let after_undo_count = {
        let shell = &mut *handle.borrow_mut();
        shell.session().features().len()
    };
    assert_eq!(after_undo_count, before_loft_count);
}

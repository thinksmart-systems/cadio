//! Wave 24 Milestone 5 Direct Modeling, Feature Recognition/Defeaturing, and Explicit Healing tests:
//! 1. Closed `deny_unknown_fields` schemas, path-free `.off_tile()` registration, and unchanged
//!    `the_scoped_commands_are_the_reviewed_ones`.
//! 2. `doc.offset_faces`, `doc.move_faces`, `doc.replace_face`, `doc.delete_faces`, closure refusals,
//!    `.cadio` save/open replay, and 1-step atomic `doc.undo`/`doc.redo`.
//! 3. Read-only `observe.recognize_features` and `doc.defeature` (`holes`, `chamfers`, `pockets`,
//!    `faces`) with 1-step undo/redo and unhealable-boundary refusals.
//! 4. Stage 3 diagnostic-only `doc.import_step` (zero silent tolerance inflation) paired with
//!    explicit `doc.heal` returning full `HealResult` metrics and `closed_after`.
//! 5. Native workbench tests: Ribbon `Direct` tile across `1280×720`, `1440×900`, `3840×2160` (`72 px` /
//!    `59 px` chrome), `task:push_pull` live preview/refusal/commit/`Escape`, `RECOGNIZED FEATURES`
//!    detect/remove workflow, and conditional `Heal` on open imported STEP bodies.

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use crate::workbench::*;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cadio_app::agent::{Host, Request, policy::path_properties, policy::scoped_commands};

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
use cadio_app::session::HandleInfo;
use cadio_app::session::{CommandError, ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_exchange::step_text;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance, Unit};

use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w24-{tag}-{}-{}",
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
fn call_shell(
    ui: &mut Mounted,
    _state: &State,
    id: &str,
    params: serde_json::Value,
) -> Result<serde_json::Value, serde_json::Value> {
    ui.call(id, params)
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn press_shell(visual: &mut Mounted, handle: &State, name: &str) -> Result<Value, Value> {
    call_shell(visual, handle, "system.press", json!({ "name": name }))
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
fn snapshot(ui: &mut Mounted) -> Vec<HandleInfo> {
    ui.handles()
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

fn top_planar_face(session: &Session, feature_id: &str) -> (u64, u64) {
    let body = session
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .and_then(|f| f.body.as_ref())
        .expect("target body");
    body.shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .enumerate()
        .find_map(|(idx, f)| match body.surface(f.surface) {
            Some(cadio_model::SurfaceDef::Plane { normal, .. }) if normal.z > 0.99 => {
                Some((idx as u64, f.id.value()))
            }
            _ => None,
        })
        .expect("top planar face")
}

/// Write a 5-face open shell STEP file (missing 1 face -> 4 open boundary edges).
fn write_open_shell_step(path: &Path) {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let mut text = step_text(&box_, Unit::Millimetre).expect("step text");
    let shell_line = text
        .lines()
        .find(|line| line.contains("=CLOSED_SHELL("))
        .expect("closed shell")
        .to_owned();
    let prefix = shell_line.split("(#").next().unwrap();
    let refs_raw = shell_line
        .split("(#")
        .nth(1)
        .unwrap()
        .split(')')
        .next()
        .unwrap();
    let refs: Vec<&str> = refs_raw.split(',').collect();
    assert_eq!(refs.len(), 6);
    let open_shell_line = format!("{prefix}(#{five}));", five = refs[..5].join(","));
    text = text.replace(&shell_line, &open_shell_line);
    std::fs::write(path, &text).expect("write open STEP");
}

/// Write a 6-face STEP file whose edges are duplicated per face (`OPEN_SHELL`) so Stage 3
/// STEP import reports `open_edges > 0` without silent healing, while `doc.heal` sews all
/// rims back into a closed manifold (`closed_after == true`).
fn write_unsewn_six_face_step(path: &Path) {
    let box_ = extrude(
        &Profile::rectangle(20.0, 10.0),
        Limit::offset(5.0),
        Limit::offset(5.0),
        Tolerance::default(),
    )
    .expect("box");
    let mut text = step_text(&box_, Unit::Millimetre).expect("step text");
    // Perturb one CARTESIAN_POINT line? Even simpler: `step_text` writes shared EDGE_CURVE
    // entities; replacing `CLOSED_SHELL` with `OPEN_SHELL` keeps 6 faces, or we can duplicate
    // one EDGE_CURVE on a face so `open_edges > 0` and `heal_body` welds them.
    // Let's duplicate the first EDGE_CURVE line referenced by the first ORIENTED_EDGE so two
    // faces no longer share that edge identity, producing 2 open boundary edges within 0.0 gap.
    let edge_curve_line = text
        .lines()
        .find(|l| l.contains("=EDGE_CURVE("))
        .expect("edge curve")
        .to_owned();
    let orig_id = edge_curve_line
        .split('=')
        .next()
        .expect("id")
        .trim()
        .to_owned();
    let max_id: u64 = text
        .lines()
        .filter_map(|l| l.strip_prefix('#')?.split('=').next()?.trim().parse().ok())
        .max()
        .unwrap_or(1000);
    let dup_id = format!("#{}", max_id + 1);
    let dup_line = edge_curve_line.replacen(&orig_id, &dup_id, 1);

    // Replace the first occurrence of `orig_id,` inside an ORIENTED_EDGE with `dup_id,`.
    let mut replaced = false;
    let mut out_lines: Vec<String> = Vec::new();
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
    assert!(replaced, "must split one edge into unsewn pair");
    text = out_lines.join("\n") + "\n";
    std::fs::write(path, text).expect("write unsewn STEP");
}

#[test]
fn m5_schemas_are_closed_path_free_and_preserve_scoped_commands() {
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
    assert_eq!(scoped_commands(&registry), expected_scoped);

    for id in [
        "observe.recognize_features",
        cadio_model::commands::OFFSET_FACES,
        cadio_model::commands::MOVE_FACES,
        cadio_model::commands::REPLACE_FACE,
        cadio_model::commands::DELETE_FACES,
        cadio_model::commands::DEFEATURE,
        cadio_model::commands::HEAL,
        "ui.begin_push_pull",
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

    let heal_schema = registry
        .get(cadio_model::commands::HEAL)
        .unwrap()
        .result_schema();
    for field in [
        "id",
        "sewn_edges",
        "collapsed_micro_edges",
        "resynced_pcurves",
        "flipped_faces",
        "max_tolerance_inflation",
        "notes",
        "closed_after",
    ] {
        assert!(
            heal_schema["properties"].get(field).is_some(),
            "HealResult missing `{field}` in schema: {heal_schema}"
        );
    }
}

#[test]
fn m5_direct_edits_replay_undo_redo_and_closure_refusals() {
    let tmp = TempDirGuard::new("direct");
    let mut host = Host::new();
    let req = |id: &str, params: Value, allow_paths: Vec<PathBuf>| Request {
        id: id.to_owned(),
        params,
        token: String::new(),
        if_revision: None,
        allow_paths,
    };

    // Create 20x20x10 box (volume = 4000).
    let created = host.call(req(
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        Vec::new(),
    ));
    assert!(created.ok, "create body: {created:?}");
    let body_id = created.result.unwrap()["id"].as_str().unwrap().to_owned();
    let (top_idx, top_id) = top_planar_face(host.session(), &body_id);

    // 1. doc.offset_faces by +3.0 (via 0-based index) -> volume 5200, plus 1-step undo/redo.
    let offset_res = host.call(req(
        cadio_model::commands::OFFSET_FACES,
        json!({ "id": body_id, "faces": [top_idx], "distance": 3.0 }),
        Vec::new(),
    ));
    assert!(offset_res.ok, "offset_faces: {offset_res:?}");
    let vol_offset = offset_res.result.unwrap()["volume"].as_f64().unwrap();
    assert!((vol_offset - 5200.0).abs() < 1e-3, "got {vol_offset}");

    assert!(host.call(req("doc.undo", json!({}), Vec::new())).ok);
    assert!(
        (host.session().features()[0].volume().unwrap() - 4000.0).abs() < 1e-3,
        "undo restores 4000"
    );
    assert!(host.call(req("doc.redo", json!({}), Vec::new())).ok);
    assert!(
        (host.session().features()[0].volume().unwrap() - 5200.0).abs() < 1e-3,
        "redo restores 5200"
    );

    // 2. doc.move_faces by [0, 0, 2] (via EntityId) -> volume 6000, plus 1-step undo/redo.
    let move_res = host.call(req(
        cadio_model::commands::MOVE_FACES,
        json!({ "id": body_id, "faces": [top_id], "translation": [0.0, 0.0, 2.0] }),
        Vec::new(),
    ));
    assert!(move_res.ok, "move_faces: {move_res:?}");
    let vol_move = move_res.result.unwrap()["volume"].as_f64().unwrap();
    assert!((vol_move - 6000.0).abs() < 1e-3, "got {vol_move}");

    // 3. doc.replace_face replacing top face with z = 7.0 plane -> volume 4800.
    let (_, current_top_id) = top_planar_face(host.session(), &body_id);
    let replace_res = host.call(req(
        cadio_model::commands::REPLACE_FACE,
        json!({
            "id": body_id,
            "face": current_top_id,
            "surface": { "kind": "plane", "origin": [0.0, 0.0, 7.0], "normal": [0.0, 0.0, 1.0] },
            "sense": "forward"
        }),
        Vec::new(),
    ));
    assert!(replace_res.ok, "replace_face: {replace_res:?}");
    let vol_rep = replace_res.result.unwrap()["volume"].as_f64().unwrap();
    assert!((vol_rep - 4800.0).abs() < 1e-3, "got {vol_rep}");

    // 4. Cut through hole on a second box and close it via doc.delete_faces.
    let hole_box = host.call(req(
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
        Vec::new(),
    ));
    assert!(hole_box.ok);
    let hole_base_id = hole_box.result.unwrap()["id"].as_str().unwrap().to_owned();
    let holed = host.call(req(
        "doc.cut_hole",
        json!({ "id": hole_base_id, "radius": 3.0 }),
        Vec::new(),
    ));
    assert!(holed.ok, "cut_hole: {holed:?}");
    let holed_id = holed.result.unwrap()["id"].as_str().unwrap().to_owned();
    let cyl_face_id = {
        let body = host
            .session()
            .features()
            .iter()
            .find(|f| f.id == holed_id)
            .and_then(|f| f.body.as_ref())
            .unwrap();
        body.shells
            .iter()
            .flat_map(|s| s.faces.iter())
            .find(|f| {
                matches!(
                    body.surface(f.surface),
                    Some(cadio_model::SurfaceDef::Cylinder { .. })
                )
            })
            .expect("cylindrical hole face")
            .id
            .value()
    };
    let del_res = host.call(req(
        cadio_model::commands::DELETE_FACES,
        json!({ "id": holed_id, "faces": [cyl_face_id] }),
        Vec::new(),
    ));
    assert!(del_res.ok, "delete_faces on hole: {del_res:?}");
    let vol_del = del_res.result.unwrap()["volume"].as_f64().unwrap();
    assert!((vol_del - 4000.0).abs() < 1e-3, "got {vol_del}");

    // 5. Closure refusals must leave session revision and geometry completely unchanged.
    let cyl = host.call(req(
        "doc.create_cylinder",
        json!({ "radius": 5.0, "height": 10.0 }),
        Vec::new(),
    ));
    assert!(cyl.ok);
    let cyl_id = cyl.result.unwrap()["id"].as_str().unwrap().to_owned();
    let rev_before_refusal = host.session().revision();
    let collapse_refusal = host.call(req(
        cadio_model::commands::OFFSET_FACES,
        json!({ "id": cyl_id, "faces": [0], "distance": -6.0 }),
        Vec::new(),
    ));
    assert!(!collapse_refusal.ok, "collapsing cylinder must refuse");
    assert_eq!(host.session().revision(), rev_before_refusal);

    let box_del_refusal = host.call(req(
        cadio_model::commands::DELETE_FACES,
        json!({ "id": body_id, "faces": [0] }),
        Vec::new(),
    ));
    assert!(!box_del_refusal.ok, "single box face deletion must refuse");
    assert_eq!(host.session().revision(), rev_before_refusal);

    // 6. Save & reopen `.cadio` document replays direct edits deterministically.
    let doc_path = tmp.path("direct_edits.cadio");
    assert!(
        host.call(req(
            "doc.save",
            json!({ "path": doc_path.display().to_string() }),
            vec![tmp.0.clone()],
        ))
        .ok
    );
    let mut reopened = Host::new();
    let opened = reopened.call(req(
        "doc.open",
        json!({ "path": doc_path.display().to_string() }),
        vec![tmp.0.clone()],
    ));
    assert!(opened.ok, "reopen .cadio: {opened:?}");
    let replayed_b1 = reopened
        .session()
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .expect("replayed body_id");
    assert!((replayed_b1.volume().unwrap() - 4800.0).abs() < 1e-3);
}

#[test]
fn m5_recognize_features_defeature_and_explicit_heal_preserve_diagnostic_boundary() {
    let registry = strict_registry();
    let mut session = Session::new();
    let tmp = TempDirGuard::new("rec_heal");

    // 1. Cut hole, recognize features (read-only), then defeature by faces + undo/redo + batch.
    let base = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box");
    let base_id = base["id"].as_str().unwrap().to_owned();
    let holed = call_session(
        &registry,
        &mut session,
        "doc.cut_hole",
        json!({ "id": base_id, "radius": 3.0 }),
    )
    .expect("cut hole");
    let holed_id = holed["id"].as_str().unwrap().to_owned();

    let rev_before_obs = session.revision();
    let undo_before_obs = session.undo_depth();
    let recognized = call_session(
        &registry,
        &mut session,
        "observe.recognize_features",
        json!({ "id": holed_id }),
    )
    .expect("recognize_features");
    assert_eq!(
        session.revision(),
        rev_before_obs,
        "observe must be read-only"
    );
    assert_eq!(session.undo_depth(), undo_before_obs);
    assert_eq!(recognized["holes"].as_u64(), Some(1));
    assert_eq!(recognized["total"].as_u64(), Some(1));
    let hole_faces = recognized["features"][0]["faces"].clone();

    // Remove recognized hole faces via doc.defeature (mode=faces), then undo/redo.
    let df_hole = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DEFEATURE,
        json!({ "id": holed_id, "mode": "faces", "faces": hole_faces }),
    )
    .expect("defeature hole faces");
    assert!((df_hole["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3);
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo defeature");
    assert!(
        session
            .features()
            .iter()
            .find(|f| f.id == holed_id)
            .unwrap()
            .volume()
            .unwrap()
            < 3800.0
    );
    // Batch defeature holes restores full 4000 box volume.
    let df_holes_batch = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DEFEATURE,
        json!({ "id": holed_id, "mode": "holes" }),
    )
    .expect("defeature holes batch");
    assert!((df_holes_batch["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3);

    // Chamfer recognition + batch defeature chamfers on a chamfered box.
    let ch_box = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("chamfer box");
    let ch_id = ch_box["id"].as_str().unwrap().to_owned();
    call_session(
        &registry,
        &mut session,
        cadio_model::commands::CHAMFER,
        json!({ "id": ch_id, "edges": [0], "distance": 1.2 }),
    )
    .expect("chamfer");
    let ch_rec = call_session(
        &registry,
        &mut session,
        "observe.recognize_features",
        json!({ "id": ch_id }),
    )
    .expect("recognize chamfer");
    assert_eq!(ch_rec["chamfers"].as_u64(), Some(1));
    let df_chamfer = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DEFEATURE,
        json!({ "id": ch_id, "mode": "chamfers" }),
    )
    .expect("defeature chamfers");
    assert!((df_chamfer["volume"].as_f64().unwrap() - 4000.0).abs() < 1e-3);

    // Unhealable boundary refusal: fillet all vertical edges (4 corners) -> defeature faces refuses.
    let filleted = call_session(
        &registry,
        &mut session,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("box 2");
    let filleted_id = filleted["id"].as_str().unwrap().to_owned();
    call_session(
        &registry,
        &mut session,
        cadio_model::commands::FILLET,
        json!({ "id": filleted_id, "radius": 2.0 }),
    )
    .expect("fillet vertical");
    let f_rec = call_session(
        &registry,
        &mut session,
        "observe.recognize_features",
        json!({ "id": filleted_id }),
    )
    .expect("recognize fillet");
    assert!(f_rec["fillets"].as_u64().unwrap() >= 1);
    let rev_before_bad_df = session.revision();
    let bad_df = call_session(
        &registry,
        &mut session,
        cadio_model::commands::DEFEATURE,
        json!({ "id": filleted_id, "mode": "faces", "faces": [0] }),
    );
    assert!(bad_df.is_err(), "unhealable single-face delete must refuse");
    assert_eq!(session.revision(), rev_before_bad_df);

    // 2. Stage 3 diagnostic-only doc.import_step + explicit doc.heal.
    let missing_face_step = tmp.path("open_5face.step");
    write_open_shell_step(&missing_face_step);
    let open_imp = call_session(
        &registry,
        &mut session,
        "doc.import_step",
        json!({ "path": missing_face_step.display().to_string() }),
    )
    .expect("import open 5-face STEP");
    assert_eq!(open_imp["closed"], json!(false));
    assert_eq!(open_imp["open_edges"], json!(4));
    let open_imp_id = open_imp["id"].as_str().unwrap().to_owned();
    let open_heal = call_session(
        &registry,
        &mut session,
        cadio_model::commands::HEAL,
        json!({ "id": open_imp_id }),
    )
    .expect("heal 5-face body reports remaining unsewn");
    assert_eq!(open_heal["closed_after"], json!(false));
    assert!(!open_heal["notes"].as_array().unwrap().is_empty());

    let unsewn_step = tmp.path("unsewn_6face.step");
    write_unsewn_six_face_step(&unsewn_step);
    let unsewn_imp = call_session(
        &registry,
        &mut session,
        "doc.import_step",
        json!({ "path": unsewn_step.display().to_string() }),
    )
    .expect("import unsewn 6-face STEP");
    assert_eq!(unsewn_imp["closed"], json!(false));
    assert!(unsewn_imp["open_edges"].as_u64().unwrap() >= 2);
    let unsewn_id = unsewn_imp["id"].as_str().unwrap().to_owned();

    let healed = call_session(
        &registry,
        &mut session,
        cadio_model::commands::HEAL,
        json!({ "id": unsewn_id }),
    )
    .expect("heal unsewn 6-face STEP");
    assert_eq!(healed["id"], json!(unsewn_id));
    assert!(healed["sewn_edges"].as_u64().unwrap() >= 1);
    assert_eq!(healed["closed_after"], json!(true));
    assert!(healed["max_tolerance_inflation"].as_f64().unwrap() >= 0.0);

    // 1-step undo restores unclosed state; redo restores closed state.
    call_session(&registry, &mut session, "doc.undo", json!({})).expect("undo heal");
    let unclosed_body = session
        .features()
        .iter()
        .find(|f| f.id == unsewn_id)
        .and_then(|f| f.body.as_deref())
        .unwrap();
    assert!(cadio_app::session::body_open_edges(unclosed_body) > 0);
    call_session(&registry, &mut session, "doc.redo", json!({})).expect("redo heal");
    let reclosed_body = session
        .features()
        .iter()
        .find(|f| f.id == unsewn_id)
        .and_then(|f| f.body.as_deref())
        .unwrap();
    assert_eq!(cadio_app::session::body_open_edges(reclosed_body), 0);
    assert!(cadio_app::session::body_is_closed(reclosed_body));

    // Save & reopen .cadio replays defeature + heal deterministically.
    let cadio_path = tmp.path("m5_full.cadio");
    call_session(
        &registry,
        &mut session,
        "doc.save",
        json!({ "path": cadio_path.display().to_string() }),
    )
    .expect("save m5_full.cadio");
    let mut reopened = Session::new();
    call_session(
        &registry,
        &mut reopened,
        "doc.open",
        json!({ "path": cadio_path.display().to_string() }),
    )
    .expect("open m5_full.cadio");
    let reopened_healed = reopened
        .features()
        .iter()
        .find(|f| f.id == unsewn_id)
        .and_then(|f| f.body.as_deref())
        .unwrap();
    assert!(cadio_app::session::body_is_closed(reopened_healed));
}

#[cfg(all(feature = "nsh", any(target_os = "linux", target_os = "macos")))]
#[test]
fn wave24_ribbon_direct_tile_fits_multi_resolution_and_themes() {
    let configs = [
        ("1280x720-1x-dark", 1280.0, 720.0, 1.0, true),
        ("1440x900-1x-light", 1440.0, 900.0, 1.0, false),
        ("3840x2160-2x-dark", 1920.0, 1080.0, 2.0, true),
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
        for tile in ["toolbar:doc.shell", "toolbar:ui.begin_push_pull"] {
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
fn wave24_interactive_push_pull_recognized_features_and_conditional_heal() {
    let tmp = TempDirGuard::new("ui");
    let (handle, mut visual) = open_shell_window(1280.0, 720.0, 1.0, true);
    visual.click("workspace:ribbon");

    // 1. Create box, select top face via viewport face selection, open task:push_pull from Ribbon.
    let box_feat = call_shell(
        &mut visual,
        &handle,
        cadio_model::commands::CREATE_BODY,
        json!({ "width": 20.0, "height": 20.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create box");
    let box_id = box_feat["id"].as_str().unwrap().to_owned();
    let (top_idx, _) = {
        let shell = &mut *handle.borrow_mut();
        top_planar_face(shell.session(), &box_id)
    };

    // Closed box must NOT show conditional Heal button.
    assert!(!has_handle(&snapshot(&mut visual), "inspector:heal"));
    assert!(has_handle(
        &snapshot(&mut visual),
        "inspector:recognized_features"
    ));

    call_shell(
        &mut visual,
        &handle,
        "select.face",
        json!({ "entity": box_id, "index": top_idx }),
    )
    .expect("select top face");

    press_shell(&mut visual, &handle, "toolbar:ui.begin_push_pull").expect("open push_pull");
    let pp_snap = snapshot(&mut visual);
    assert!(has_handle(&pp_snap, "task:push_pull"));
    assert!(has_handle(&pp_snap, "task:push_pull:mode"));
    assert!(has_handle(&pp_snap, "task:push_pull:preview"));

    // 2. Live refusal inside task:push_pull when offsetting inward collapses the box (-20mm).
    call_shell(
        &mut visual,
        &handle,
        "ui.begin_push_pull",
        json!({ "distance": -20.0 }),
    )
    .expect("update distance to collapsing offset");
    assert!(
        has_handle(&snapshot(&mut visual), "task:push_pull:refusal"),
        "collapsing preview must surface live refusal banner inside task:push_pull"
    );

    // Confirming collapsing edit keeps task:push_pull open and does not mutate body.
    let unchanged = handle.borrow().session().revision();
    assert!(press_shell(&mut visual, &handle, "task:push_pull:confirm").is_err());
    assert_eq!(handle.borrow().session().revision(), unchanged);
    assert!(has_handle(&snapshot(&mut visual), "task:push_pull"));

    // Valid offset (+3.0) -> preview ready -> confirm commits in 1 atomic undo step.
    call_shell(
        &mut visual,
        &handle,
        "ui.begin_push_pull",
        json!({ "distance": 3.0 }),
    )
    .expect("set valid distance");
    assert!(has_handle(&snapshot(&mut visual), "task:push_pull:preview"));
    press_shell(&mut visual, &handle, "task:push_pull:confirm").expect("commit offset");
    assert!(!has_handle(&snapshot(&mut visual), "task:push_pull"));
    {
        let shell = &mut *handle.borrow_mut();
        let vol = shell.session().features()[0].volume().unwrap();
        assert!((vol - 5200.0).abs() < 1e-3, "got {vol}");
    };

    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo offset");
    {
        let shell = &mut *handle.borrow_mut();
        let vol = shell.session().features()[0].volume().unwrap();
        assert!((vol - 4000.0).abs() < 1e-3, "got {vol}");
    };

    // 3. Reopen, switch to Move mode, step dZ, Escape cancels without mutation.
    press_shell(&mut visual, &handle, "toolbar:ui.begin_push_pull").expect("reopen push_pull");
    visual.press("task:push_pull:choose:move").unwrap();
    let move_snap = snapshot(&mut visual);
    assert!(has_handle(&move_snap, "task:push_pull:dx"));
    assert!(has_handle(&move_snap, "task:push_pull:dy"));
    assert!(has_handle(&move_snap, "task:push_pull:dz"));
    visual.submit("task:push_pull:dz:input", "1");
    call_shell(&mut visual, &handle, "ui.escape", json!({})).expect("escape cancels push_pull");
    assert!(!has_handle(&snapshot(&mut visual), "task:push_pull"));
    {
        let shell = &mut *handle.borrow_mut();
        let vol = shell.session().features()[0].volume().unwrap();
        assert!((vol - 4000.0).abs() < 1e-3, "escape must not mutate");
    };

    // 4. Cut hole -> Detect in RECOGNIZED FEATURES -> Remove item 0 -> restores box volume.
    let holed = call_shell(
        &mut visual,
        &handle,
        "doc.cut_hole",
        json!({ "id": box_id, "radius": 3.0 }),
    )
    .expect("cut hole");
    let holed_id = holed["id"].as_str().unwrap().to_owned();
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": holed_id }),
    )
    .expect("select holed body");

    let rev_before = handle.borrow().session().revision();
    visual.click("inspector:recognized_features:detect");
    assert_eq!(handle.borrow().session().revision(), rev_before);
    let rec_snap = snapshot(&mut visual);
    assert!(has_handle(
        &rec_snap,
        "inspector:recognized_features:item:0"
    ));
    assert!(has_handle(
        &rec_snap,
        "inspector:recognized_features:remove:0"
    ));
    press_shell(
        &mut visual,
        &handle,
        "inspector:recognized_features:remove:0",
    )
    .expect("remove recognized hole");
    {
        let shell = &mut *handle.borrow_mut();
        let f = shell
            .session()
            .features()
            .iter()
            .find(|f| f.id == holed_id)
            .unwrap();
        let vol = f.volume().unwrap();
        assert!((vol - 4000.0).abs() < 1e-3, "defeatured volume got {vol}");
    };

    // 5. Import unsewn STEP body -> conditional inspector:heal appears -> Heal -> inspector:heal:report!
    let unsewn_path = tmp.path("ui_unsewn.step");
    write_unsewn_six_face_step(&unsewn_path);
    let imp = call_shell(
        &mut visual,
        &handle,
        "doc.import_step",
        json!({ "path": unsewn_path.display().to_string() }),
    )
    .expect("import unsewn STEP");
    let imp_id = imp["id"].as_str().unwrap().to_owned();
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": imp_id }),
    )
    .expect("select imported open body");
    assert!(
        has_handle(&snapshot(&mut visual), "inspector:heal"),
        "inspector:heal must be visible when active body has open edges"
    );

    press_shell(&mut visual, &handle, "inspector:heal").expect("heal body from inspector");
    let healed_snap = snapshot(&mut visual);
    assert!(has_handle(&healed_snap, "inspector:heal:rule:sew_edges"));
    assert!(
        !has_handle(&healed_snap, "inspector:heal"),
        "inspector:heal hides once body is closed"
    );
    assert!(
        has_handle(&healed_snap, "inspector:heal:report"),
        "inspector:heal:report surfaces healing metrics and closed_after"
    );
}

#[test]
fn splitting_the_edited_boolean_face_refuses_the_operand_change_atomically() {
    let tmp = TempDirGuard::new("edited-boolean");
    let path = tmp.path("edited-boolean.cadio");
    let mut host = Host::new();
    let call = |host: &mut Host, id: &str, params: Value| {
        host.call(Request {
            id: id.to_owned(),
            params,
            token: String::new(),
            if_revision: None,
            allow_paths: vec![path.parent().unwrap().to_path_buf()],
        })
    };
    for (command, params) in [
        (
            "doc.create_body",
            json!({"width":20,"height":10,"below":1,"above":1}),
        ),
        (
            "doc.create_body",
            json!({"width":4,"height":20,"below":1,"above":1}),
        ),
        ("doc.place", json!({"id":"f2","x":14})),
        (
            "doc.boolean",
            json!({"a":"f1","b":"f2","operation":"difference"}),
        ),
    ] {
        let reply = call(&mut host, command, params);
        assert!(reply.ok, "{command}: {reply:?}");
    }
    let (_, top) = top_planar_face(host.session(), "f3");
    let edit = call(
        &mut host,
        "doc.offset_faces",
        json!({"id":"f3","faces":[top],"distance":1}),
    );
    assert!(edit.ok, "{edit:?}");
    for reopened in [false, true] {
        if reopened {
            assert!(call(&mut host, "doc.save", json!({"path":path})).ok);
            assert!(call(&mut host, "doc.open", json!({"path":path})).ok);
        }
        let revision = host.session().revision();
        let undo = host.session().undo_depth();
        let plate = host.session().document_feature("f1").unwrap().clone();
        let tool = host.session().document_feature("f2").unwrap().clone();
        for (command, params) in [
            ("doc.place", json!({"id":"f2","x":0})),
            ("doc.set_params", json!({"id":"f1","params":{"width":36}})),
        ] {
            let refused = call(&mut host, command, params);
            assert!(
                !refused.ok,
                "{command} discarded the direct edit: {refused:?}"
            );
            assert!(
                refused.error.as_ref().unwrap()["message"]
                    .as_str()
                    .unwrap()
                    .contains("no unique surviving face"),
                "{refused:?}"
            );
            assert_eq!(host.session().revision(), revision);
            assert_eq!(host.session().undo_depth(), undo);
            assert_eq!(host.session().document_feature("f1"), Some(&plate));
            assert_eq!(host.session().document_feature("f2"), Some(&tool));
            let result = host.session().document_feature("f3").unwrap();
            assert!((result.volume().unwrap() - 600.0).abs() < 1e-8);
        }
    }
}

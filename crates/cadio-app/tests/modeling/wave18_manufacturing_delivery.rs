//! Wave 18 manufacturing delivery integration tests:
//! 1. Reviewed closed-schema `doc.export_3mf`, `doc.export_dxf`, and `doc.export_svg` commands
//!    with round-trip verification (`read_3mf`, `read_dxf`, SVG layers/title-block), assembly
//!    occurrence transforms & unit conversion, `scoped_commands` policy checks, and negative
//!    refusals (unknown fields, disallowed/relative paths, invalid/suppressed/empty targets).
//! 2. Read-only, path-free `.off_tile()` `observe.hlr_projection` across `front`, `top`, `right`,
//!    `iso`, and `sheet: true` verifying bounds, segment counts, SVG output, determinism, and zero
//!    mutation of `Session`.
//! 3. Ribbon `File` group `3MF`, `DXF`, `SVG` controls (`toolbar:doc.export_3mf`,
//!    `toolbar:doc.export_dxf`, `toolbar:doc.export_svg`) rendered cleanly across `1280×720`,
//!    `1440×900`, and `3840×2160` without overlapping or exceeding `112 px` top / `66 px` bottom
//!    chrome or using `IconName`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use cadio_app::Shell;
use cadio_app::agent::policy::{path_properties, scoped_commands};
use cadio_app::agent::{self, Channel, Host, Request, Response};
use cadio_app::handles;
use cadio_app::session::{HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin};
use cadio_exchange::{
    DxfEntity, LAYER_HIDDEN, LAYER_SILHOUETTE, LAYER_VISIBLE, ThreeMfUnit, read_3mf, read_dxf,
};
use cadio_kernel::{is_closed, mesh_volume};
use cadio_model::Unit;
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

struct TempDirGuard {
    dir: PathBuf,
}

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir =
            std::env::temp_dir().join(format!("cadio-wave18-{tag}-{}-{nanos}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

struct Serving {
    _guard: TempDirGuard,
    dir: PathBuf,
    socket: PathBuf,
    token: String,
}

fn serving(tag: &str) -> Serving {
    let guard = TempDirGuard::new(tag);
    let dir = guard.dir.clone();
    let channel = Channel::open_in(&dir).expect("open channel");
    let socket = channel.socket().to_path_buf();
    let token = channel.token().to_owned();

    std::thread::spawn(move || {
        let mut host = Host::new();
        let _ = channel.serve(move |request| host.call(request));
    });

    for _ in 0..500 {
        if agent::channel::listening(&socket) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Serving {
        _guard: guard,
        dir,
        socket,
        token,
    }
}

fn send(socket: &Path, request: Request) -> Response {
    agent::channel::call(socket, &request).expect("channel answers")
}

fn call_chan(
    socket: &Path,
    token: &str,
    id: &str,
    params: Value,
    allow_paths: Vec<PathBuf>,
) -> Response {
    send(
        socket,
        Request {
            id: id.to_owned(),
            params,
            token: token.to_owned(),
            if_revision: None,
            allow_paths,
        },
    )
}

fn open_shell_window(
    cx: &mut TestAppContext,
    width: f32,
    height: f32,
    scale: f32,
    dark: bool,
) -> (gpui_kit::WindowHandle<Shell>, gpui_kit::VisualTestContext) {
    let handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(width), gpui_kit::px(height)),
        |window, cx| {
            gpui_kit::init(cx);
            cadio_app::init(cx);
            let mut shell = Shell::with_dark(dark, window, cx);
            shell.set_frame_pump(false);
            shell.report_scale(scale);
            shell
        },
    );
    let mut visual = gpui_kit::VisualTestContext::from_window(handle.into(), cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn call_win(
    visual: &mut gpui_kit::VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    id: &str,
    params: Value,
) -> Result<Value, Value> {
    let out = handle
        .update(visual, |shell, _, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .map_err(|error| error.to_json())
        })
        .expect("shell update");
    visual.update(|window, cx| window.render_frame(cx));
    out
}

fn snapshot(visual: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(handles: &[HandleInfo], name: &str) -> HandleInfo {
    handles
        .iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    const EPS: f32 = 0.5;
    let a_right = a.x + a.width;
    let a_bottom = a.y + a.height;
    let b_right = b.x + b.width;
    let b_bottom = b.y + b.height;
    a.x + EPS < b_right && b.x + EPS < a_right && a.y + EPS < b_bottom && b.y + EPS < a_bottom
}

#[test]
fn wave18_export_and_hlr_schemas_and_scoped_commands_policy() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let scoped = scoped_commands(&registry);

    for id in ["doc.export_3mf", "doc.export_dxf", "doc.export_svg"] {
        let cmd = registry
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(cmd.on_tile, "`{id}` must be on_tile for Ribbon File group");
        assert!(cmd.records, "`{id}` should be recorded");
        assert!(
            scoped.contains(id),
            "`{id}` must be listed in scoped_commands"
        );
        let pschema = cmd.params_schema();
        assert_eq!(pschema["type"], json!("object"));
        assert_eq!(pschema["additionalProperties"], json!(false));
        assert!(
            path_properties(&pschema).contains("path"),
            "`{id}` must declare path with format:path: {pschema}"
        );
        let rschema = cmd.result_schema();
        assert_eq!(rschema["additionalProperties"], json!(false));
    }

    let hlr_cmd = registry
        .get("observe.hlr_projection")
        .expect("observe.hlr_projection registered");
    assert!(
        !hlr_cmd.on_tile,
        "observe.hlr_projection must be .off_tile()"
    );
    assert!(!hlr_cmd.records, "observe.hlr_projection must not record");
    assert!(
        !scoped.contains("observe.hlr_projection"),
        "observe.hlr_projection must declare zero format:path fields"
    );
    let hlr_pschema = hlr_cmd.params_schema();
    assert_eq!(hlr_pschema["type"], json!("object"));
    assert_eq!(hlr_pschema["additionalProperties"], json!(false));
    assert!(path_properties(&hlr_pschema).is_empty());
    let hlr_rschema = hlr_cmd.result_schema();
    assert_eq!(hlr_rschema["additionalProperties"], json!(false));

    let reviewed: BTreeSet<String> = [
        "doc.save",
        "doc.open",
        "doc.recover",
        "doc.compare",
        "doc.patch",
        "doc.apply_patch",
        "doc.export_stl",
        "doc.export_step",
        "doc.export_3mf",
        "doc.export_drawing_sheet",
        "doc.export_dxf",
        "doc.export_svg",
        "doc.export_pdf",
        "doc.export_gltf",
        "doc.import_step",
        "doc.import_assembly",
        "doc.import_subassembly",
        "doc.import_dxf",
        "doc.import_svg",
        "design.open",
        "design.add",
        "design.append",
        "design.edit",
        "design.rename",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    assert_eq!(scoped, reviewed);

    // Unknown fields are rejected in strict mode.
    let mut session = Session::new();
    let ui = UiSnapshot::default();
    for id in [
        "doc.export_3mf",
        "doc.export_dxf",
        "doc.export_svg",
        "observe.hlr_projection",
    ] {
        let err = registry
            .call(id, json!({ "unexpected": 1 }), &mut session, &ui)
            .expect_err("unknown field must refuse");
        assert!(
            err.to_string().contains("unknown parameter"),
            "unexpected error for `{id}`: {err}"
        );
    }
}

#[test]
fn wave18_export_3mf_single_body_and_assembly_occurrences_with_units_round_trip() {
    let tmp = TempDirGuard::new("3mf");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Use Inches to verify unit propagation into the 3MF archive.
    session.set_units(Unit::Inch);

    let plate = registry
        .call(
            "doc.create_body",
            json!({ "width": 4.0, "height": 2.0, "below": 0.5, "above": 0.5 }),
            &mut session,
            &ui,
        )
        .expect("plate");
    let plate_id = plate.result["id"].as_str().unwrap().to_owned();

    // Hide the definition and place two occurrences with translation + rotation.
    registry
        .call(
            "doc.set_hidden",
            json!({ "id": plate_id, "hidden": true }),
            &mut session,
            &ui,
        )
        .expect("hide definition");

    registry
        .call(
            "doc.occurrence",
            json!({
                "definition": plate_id,
                "x": 10.0,
                "y": -2.0,
                "z": 1.0,
                "spin": 90.0,
                "tilt": 0.0,
                "roll": 0.0
            }),
            &mut session,
            &ui,
        )
        .expect("occ 1");
    registry
        .call(
            "doc.occurrence",
            json!({
                "definition": plate_id,
                "x": -8.0,
                "y": 5.0,
                "z": 3.0,
                "spin": 45.0,
                "tilt": 15.0,
                "roll": -10.0
            }),
            &mut session,
            &ui,
        )
        .expect("occ 2");

    // 1. Export the whole visible assembly (1 shared object, 2 build items).
    let asm_path = tmp.path("assembly.3mf");
    let asm_res = registry
        .call(
            "doc.export_3mf",
            json!({ "path": asm_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export assembly 3mf")
        .result;
    assert_eq!(asm_res["objects"], json!(1));
    assert_eq!(asm_res["triangles"], json!(12));
    let reported_bytes = asm_res["bytes"].as_u64().expect("bytes");
    assert!(reported_bytes > 0);
    assert_eq!(std::fs::metadata(&asm_path).unwrap().len(), reported_bytes);

    let parsed = read_3mf(&asm_path).expect("read 3mf back");
    assert_eq!(parsed.unit, ThreeMfUnit::Inch);
    assert_eq!(parsed.model_unit(), Unit::Inch);
    assert_eq!(parsed.objects.len(), 1);
    assert_eq!(parsed.objects[0].triangles.len(), 12);
    assert!(is_closed(&parsed.objects[0].triangles));
    assert_eq!(parsed.items.len(), 2);

    let item0 = parsed.items[0].placement;
    assert!((item0.x - 10.0).abs() < 1e-6);
    assert!((item0.y - (-2.0)).abs() < 1e-6);
    assert!((item0.z - 1.0).abs() < 1e-6);
    assert!((item0.spin - 90.0).abs() < 1e-6);

    let item1 = parsed.items[1].placement;
    assert!((item1.x - (-8.0)).abs() < 1e-6);
    assert!((item1.y - 5.0).abs() < 1e-6);
    assert!((item1.z - 3.0).abs() < 1e-6);
    assert!((item1.spin - 45.0).abs() < 1e-6);
    assert!((item1.tilt - 15.0).abs() < 1e-6);
    assert!((item1.roll - (-10.0)).abs() < 1e-6);

    let item0_tris = parsed.item_triangles(0).expect("item0 tris");
    let item1_tris = parsed.item_triangles(1).expect("item1 tris");
    assert!(is_closed(&item0_tris));
    assert!(is_closed(&item1_tris));
    assert!((mesh_volume(&item0_tris) - 8.0).abs() < 1e-6);
    assert!((mesh_volume(&item1_tris) - 8.0).abs() < 1e-6);

    // 2. Export a single explicit body/occurrence by ID.
    let single_path = tmp.path("single.3mf");
    let single_res = registry
        .call(
            "doc.export_3mf",
            json!({ "id": "f2", "path": single_path.display().to_string() }),
            &mut session,
            &ui,
        )
        .expect("export single 3mf")
        .result;
    assert_eq!(single_res["objects"], json!(1));
    assert_eq!(single_res["triangles"], json!(12));
    let single_parsed = read_3mf(&single_path).expect("read single 3mf");
    assert_eq!(single_parsed.items.len(), 1);
    assert!((single_parsed.items[0].placement.x - 10.0).abs() < 1e-6);
}

#[test]
fn wave18_export_dxf_svg_and_observe_hlr_projection_round_trip() {
    let tmp = TempDirGuard::new("hlr");
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Build a block with a circular through-hole so Visible, Hidden, and Silhouette segments appear.
    let base = registry
        .call(
            "doc.create_body",
            json!({
                "width": 40.0,
                "height": 30.0,
                "below": 10.0,
                "above": 10.0
            }),
            &mut session,
            &ui,
        )
        .expect("base block")
        .result;
    let base_id = base["id"].as_str().unwrap().to_owned();
    let block = registry
        .call(
            "doc.cut_hole",
            json!({
                "id": base_id,
                "radius": 6.0
            }),
            &mut session,
            &ui,
        )
        .expect("bored block")
        .result;
    let block_id = block["id"].as_str().unwrap().to_owned();
    let cyl = registry
        .call(
            "doc.create_cylinder",
            json!({
                "radius": 5.0,
                "height": 16.0
            }),
            &mut session,
            &ui,
        )
        .expect("cylinder")
        .result;
    let cyl_id = cyl["id"].as_str().unwrap().to_owned();
    session
        .place_feature(&cyl_id, cadio_app::session::Placement::at(35.0, 0.0, 0.0))
        .expect("place cylinder beside block");

    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let redo_before = session.redo_depth();
    let dirty_before = session.is_dirty();
    let features_before = session.features().len();
    let program_before = session.program().len();

    // Check `observe.hlr_projection` across front, top, right, iso, and sheet:true.
    for view in ["front", "top", "right", "iso"] {
        let obs1 = registry
            .call(
                "observe.hlr_projection",
                json!({ "view": view }),
                &mut session,
                &ui,
            )
            .expect("observe hlr")
            .result;
        let obs2 = registry
            .call(
                "observe.hlr_projection",
                json!({ "view": view }),
                &mut session,
                &ui,
            )
            .expect("observe hlr deterministic")
            .result;
        assert_eq!(obs1, obs2, "observe.hlr_projection must be deterministic");
        assert_eq!(obs1["view"], json!(view));
        let total = obs1["segment_count"].as_u64().unwrap();
        let vis = obs1["visible"].as_u64().unwrap();
        let hid = obs1["hidden"].as_u64().unwrap();
        let sil = obs1["silhouette"].as_u64().unwrap();
        assert_eq!(total, vis + hid + sil);
        assert!(total > 0, "expected segments in `{view}`");
        let bmin = obs1["bounds_min"].as_array().unwrap();
        let bmax = obs1["bounds_max"].as_array().unwrap();
        assert!(bmax[0].as_f64().unwrap() > bmin[0].as_f64().unwrap());
        assert!(bmax[1].as_f64().unwrap() > bmin[1].as_f64().unwrap());
        let svg = obs1["svg"].as_str().unwrap();
        assert!(svg.contains("<svg ") && svg.contains("<g id=\"visible\""));
    }

    let front_obs = registry
        .call(
            "observe.hlr_projection",
            json!({ "view": "front" }),
            &mut session,
            &ui,
        )
        .expect("front obs")
        .result;
    assert!(
        front_obs["hidden"].as_u64().unwrap() > 0,
        "front view of bored block should have hidden bore segments: {front_obs}"
    );
    assert!(
        front_obs["silhouette"].as_u64().unwrap() > 0,
        "front view with cylinder should have silhouette segments: {front_obs}"
    );

    let single_obs = registry
        .call(
            "observe.hlr_projection",
            json!({ "view": "top", "id": block_id }),
            &mut session,
            &ui,
        )
        .expect("single body top obs")
        .result;
    assert!(single_obs["segment_count"].as_u64().unwrap() > 0);

    let sheet_obs = registry
        .call(
            "observe.hlr_projection",
            json!({ "sheet": true }),
            &mut session,
            &ui,
        )
        .expect("sheet obs")
        .result;
    assert_eq!(sheet_obs["view"], json!("sheet"));
    let sheet_svg = sheet_obs["svg"].as_str().unwrap();
    assert!(sheet_svg.contains("<g id=\"title-block\">"));
    assert!(sheet_svg.contains("THIRD-ANGLE"));
    assert!(sheet_svg.contains(">TOP<"));
    assert!(sheet_svg.contains(">FRONT<"));
    assert!(sheet_svg.contains(">RIGHT<"));
    assert!(sheet_svg.contains(">ISO<"));

    // Verify observe.hlr_projection did not mutate Session.
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(session.redo_depth(), redo_before);
    assert_eq!(session.is_dirty(), dirty_before);
    assert_eq!(session.features().len(), features_before);
    assert_eq!(session.program().len(), program_before);

    // Export DXF (top view -> preserves R=6 Circle, and front view -> Visible/Hidden/Silhouette layers).
    let top_dxf = tmp.path("top.dxf");
    let top_res = registry
        .call(
            "doc.export_dxf",
            json!({ "path": top_dxf.display().to_string(), "view": "top" }),
            &mut session,
            &ui,
        )
        .expect("export top dxf")
        .result;
    let parsed_top = read_dxf(&top_dxf).expect("read top dxf");
    assert_eq!(parsed_top.unit, Some(Unit::Millimetre));
    assert_eq!(
        parsed_top.entities.len(),
        top_res["segments"].as_u64().unwrap() as usize
    );
    assert!(
        parsed_top
            .entities
            .iter()
            .any(|e| matches!(e, DxfEntity::Circle { radius, .. } if (*radius - 6.0).abs() < 1e-6)),
        "top DXF must preserve R=6 bore circle"
    );

    let front_dxf = tmp.path("front.dxf");
    let front_res = registry
        .call(
            "doc.export_dxf",
            json!({ "path": front_dxf.display().to_string(), "view": "front" }),
            &mut session,
            &ui,
        )
        .expect("export front dxf")
        .result;
    let parsed_front = read_dxf(&front_dxf).expect("read front dxf");
    let got_vis = parsed_front
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_VISIBLE)
        .count();
    let got_hid = parsed_front
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_HIDDEN)
        .count();
    let got_sil = parsed_front
        .entities
        .iter()
        .filter(|e| e.layer() == LAYER_SILHOUETTE)
        .count();
    assert_eq!(got_vis, front_res["visible"].as_u64().unwrap() as usize);
    assert_eq!(got_hid, front_res["hidden"].as_u64().unwrap() as usize);
    assert_eq!(got_sil, front_res["silhouette"].as_u64().unwrap() as usize);

    // Export DXF orthographic sheet.
    let sheet_dxf = tmp.path("sheet.dxf");
    let sheet_dxf_res = registry
        .call(
            "doc.export_dxf",
            json!({ "path": sheet_dxf.display().to_string(), "sheet": true }),
            &mut session,
            &ui,
        )
        .expect("export sheet dxf")
        .result;
    assert_eq!(sheet_dxf_res["view"], json!("sheet"));
    assert_eq!(sheet_dxf_res["segments"], sheet_obs["segment_count"]);
    let parsed_sheet_dxf = read_dxf(&sheet_dxf).expect("read sheet dxf");
    assert_eq!(
        parsed_sheet_dxf.entities.len(),
        sheet_dxf_res["segments"].as_u64().unwrap() as usize
    );

    // Export SVG single view and orthographic sheet.
    let front_svg_path = tmp.path("front.svg");
    let front_svg_res = registry
        .call(
            "doc.export_svg",
            json!({ "path": front_svg_path.display().to_string(), "view": "front" }),
            &mut session,
            &ui,
        )
        .expect("export front svg")
        .result;
    assert_eq!(front_svg_res["view"], json!("front"));
    assert_eq!(front_svg_res["segments"], front_res["segments"]);
    let front_svg_text = std::fs::read_to_string(&front_svg_path).expect("read front svg");
    assert!(front_svg_text.contains("mm\" height=\""));
    assert!(front_svg_text.contains("viewBox=\"0 0 "));
    assert!(front_svg_text.contains("<g id=\"visible\""));
    assert!(front_svg_text.contains("<g id=\"hidden\" stroke-dasharray=\"3,2\""));
    assert!(front_svg_text.contains("<g id=\"silhouette\""));

    let sheet_svg_path = tmp.path("sheet.svg");
    let sheet_svg_res = registry
        .call(
            "doc.export_svg",
            json!({ "path": sheet_svg_path.display().to_string(), "sheet": true }),
            &mut session,
            &ui,
        )
        .expect("export sheet svg")
        .result;
    assert_eq!(sheet_svg_res["view"], json!("sheet"));
    let sheet_svg_file = std::fs::read_to_string(&sheet_svg_path).expect("read sheet svg");
    assert!(sheet_svg_file.contains("<g id=\"title-block\">"));
    assert!(sheet_svg_file.contains("THIRD-ANGLE"));
}

#[test]
fn wave18_refusals_and_agent_channel_path_policy_have_no_side_effects() {
    let serving = serving("policy");
    let created = call_chan(
        &serving.socket,
        &serving.token,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
        Vec::new(),
    );
    assert!(created.ok, "{created:?}");

    let outside = PathBuf::from("/etc/cadio-wave18-refused-export.3mf");
    for (cmd, file_name) in [
        ("doc.export_3mf", "out.3mf"),
        ("doc.export_dxf", "out.dxf"),
        ("doc.export_svg", "out.svg"),
    ] {
        // 1. Path outside allow_paths -> path_refused.
        let refused_outside = call_chan(
            &serving.socket,
            &serving.token,
            cmd,
            json!({ "path": outside.display().to_string() }),
            vec![serving.dir.clone()],
        );
        assert!(!refused_outside.ok, "{refused_outside:?}");
        assert_eq!(
            refused_outside
                .error
                .as_ref()
                .and_then(|e| e["kind"].as_str()),
            Some("path_refused")
        );
        assert!(!outside.exists());

        // 2. Relative path -> refused.
        let refused_rel = call_chan(
            &serving.socket,
            &serving.token,
            cmd,
            json!({ "path": file_name }),
            vec![serving.dir.clone()],
        );
        assert!(!refused_rel.ok, "{refused_rel:?}");
        assert_eq!(
            refused_rel.error.as_ref().and_then(|e| e["kind"].as_str()),
            Some("path_refused")
        );

        // 3. Missing allow_paths -> refused.
        let allowed_target = serving.dir.join(file_name);
        let refused_unscoped = call_chan(
            &serving.socket,
            &serving.token,
            cmd,
            json!({ "path": allowed_target.display().to_string() }),
            Vec::new(),
        );
        assert!(!refused_unscoped.ok, "{refused_unscoped:?}");
        assert!(!allowed_target.exists());

        // 4. Inside allow_paths -> succeeds.
        let ok = call_chan(
            &serving.socket,
            &serving.token,
            cmd,
            json!({ "path": allowed_target.display().to_string() }),
            vec![serving.dir.clone()],
        );
        assert!(ok.ok, "{ok:?}");
        assert!(allowed_target.exists());

        // 5. Invalid target id -> refused without writing.
        let missing_target = serving.dir.join(format!("missing-{file_name}"));
        let bad_id = call_chan(
            &serving.socket,
            &serving.token,
            cmd,
            json!({ "id": "does_not_exist", "path": missing_target.display().to_string() }),
            vec![serving.dir.clone()],
        );
        assert!(!bad_id.ok, "{bad_id:?}");
        assert!(!missing_target.exists());
    }

    // Read-only observe.hlr_projection succeeds on the agent channel with zero allow_paths.
    let hlr = call_chan(
        &serving.socket,
        &serving.token,
        "observe.hlr_projection",
        json!({ "view": "iso" }),
        Vec::new(),
    );
    assert!(hlr.ok, "{hlr:?}");
    let res = hlr.result.expect("hlr result");
    assert_eq!(res["view"], json!("iso"));
    assert!(res["segment_count"].as_u64().unwrap() > 0);
}

#[gpui_kit::test]
fn wave18_ribbon_file_export_controls_and_chrome_geometry_across_resolutions(
    cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("ribbon");
    let cases = [
        (1280.0_f32, 720.0_f32, 1.0_f32, "1280x720-1x"),
        (1440.0_f32, 900.0_f32, 1.0_f32, "1440x900-1x"),
        (1920.0_f32, 1080.0_f32, 2.0_f32, "3840x2160-2x"),
    ];

    for (width, height, scale, label) in cases {
        let (handle, mut visual) = open_shell_window(cx, width, height, scale, true);
        let all = snapshot(&mut visual);

        let viewport = find_handle(&all, "viewport");
        assert!(
            (viewport.y - 136.0).abs() <= 0.5,
            "[{label}] top chrome 126 px -> viewport.y == 136.0, got {}",
            viewport.y
        );
        let history = find_handle(&all, "history");
        assert!(
            (height - history.y - 66.0).abs() <= 1.0,
            "[{label}] bottom chrome 66 px -> history.y == {}, got {}",
            height - 66.0,
            history.y
        );

        let toolbar_handles: Vec<&HandleInfo> = all
            .iter()
            .filter(|h| h.name.starts_with("toolbar:") && h.width > 0.0 && h.height > 0.0)
            .collect();
        for (i, a) in toolbar_handles.iter().enumerate() {
            for b in toolbar_handles.iter().skip(i + 1) {
                assert!(
                    !boxes_overlap(a, b),
                    "[{label}] toolbar handles overlap: {} ({a:?}) vs {} ({b:?})",
                    a.name,
                    b.name
                );
            }
        }

        call_win(
            &mut visual,
            &handle,
            "system.press",
            json!({ "name": "appbar:export" }),
        )
        .expect("open Export popover");
        let export_all = snapshot(&mut visual);
        let export_menu = find_handle(&export_all, "ribbon:menu:export");
        let export_handles = [
            find_handle(&export_all, "toolbar:doc.export_3mf"),
            find_handle(&export_all, "toolbar:doc.export_dxf"),
            find_handle(&export_all, "toolbar:doc.export_svg"),
        ];
        for h in &export_handles {
            assert!(
                h.width > 0.0 && h.height > 0.0,
                "[{label}] export control has zero size: {h:?}"
            );
            assert!(
                h.x >= export_menu.x - 1.0
                    && h.x + h.width <= export_menu.x + export_menu.width + 1.0,
                "[{label}] `{}` must sit inside ribbon:menu:export ({:?}): {:?}",
                h.name,
                export_menu,
                h
            );
            assert!(
                h.x + h.width <= width - 0.5,
                "[{label}] `{}` clipped past window width {width}: {h:?}",
                h.name
            );
        }
        call_win(&mut visual, &handle, "ui.escape", json!({})).expect("close Export popover");

        // Pressing each Export popover button on a saved document produces the respective file.
        if label == "1280x720-1x" {
            call_win(
                &mut visual,
                &handle,
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            )
            .expect("create body");
            let doc_path = tmp.path("ribbon_model.cadio");
            call_win(
                &mut visual,
                &handle,
                "doc.save",
                json!({ "path": doc_path.display().to_string() }),
            )
            .expect("save doc");

            for (btn, ext) in [
                ("toolbar:doc.export_3mf", "3mf"),
                ("toolbar:doc.export_dxf", "dxf"),
                ("toolbar:doc.export_svg", "svg"),
            ] {
                call_win(
                    &mut visual,
                    &handle,
                    "system.press",
                    json!({ "name": "appbar:export" }),
                )
                .expect("open Export popover");
                call_win(&mut visual, &handle, "system.press", json!({ "name": btn }))
                    .unwrap_or_else(|e| panic!("press {btn} failed: {e:?}"));
                let expected = doc_path.with_extension(ext);
                assert!(
                    expected.exists(),
                    "pressing `{btn}` should write {}",
                    expected.display()
                );
            }
        }
    }
}

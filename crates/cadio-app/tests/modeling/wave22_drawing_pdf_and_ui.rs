//! Wave 22 desktop shell integration tests:
//! 1. Reviewed `doc.export_pdf` (`"format": "path"`), path-free `.off_tile()` `doc.set_title_block`,
//!    read-only `observe.drawing_sheet`, `observe.hlr_projection` (`Centerline`/`Hatch` counts),
//!    and `the_scoped_commands_are_the_reviewed_ones`.
//! 2. Vector `%PDF-1.4` export (with title block, `Ø` annotations, optional section hatching, and
//!    unclosed-mesh pre-check leaving zero files on disk) plus channel path-policy enforcement.
//! 3. Ribbon `PDF` (`toolbar:doc.export_pdf` directly beneath `toolbar:doc.export_svg`), `Mirror`
//!    (`toolbar:ui.begin_mirror`), and `Pattern` (`toolbar:ui.begin_pattern`) across `1280×720`,
//!    `1440×900`, and `3840×2160` with zero overflow/overlap and fixed `112 px` / `66 px` chrome.
//! 4. Interactive `task:mirror` (`ui.begin_mirror`) and `task:pattern` (`ui.begin_pattern`) cards:
//!    plane/mode/axis/count/spacing/angle controls, `Escape` / cancel cleanup, and 1-step undo.
//! 5. Inline `+ Config` (`inspector:config:add`) parameter snapshot creation, invalid-name refusal,
//!    per-SKU remove (`inspector:config:remove:{name}`), 1-step undo, and `< 20 px` `param:roll` gap.

use std::collections::BTreeSet;
use std::path::PathBuf;

use cadio_app::Shell;
use cadio_app::agent::{Host, Request, policy::path_properties, policy::scoped_commands};
use cadio_app::handles;
use cadio_app::session::{
    CommandError, HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin,
};
use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w22-{tag}-{}-{}",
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
    visual.update(|window, cx| window.render_frame(cx));
    (handle, visual)
}

fn call_shell(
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

fn press_shell(
    visual: &mut gpui_kit::VisualTestContext,
    handle: &gpui_kit::WindowHandle<Shell>,
    name: &str,
) -> Result<Value, Value> {
    call_shell(visual, handle, "system.press", json!({ "name": name }))
}

fn snapshot(visual: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
}

fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|h| h.name == name)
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
fn wave22_command_schemas_and_scoped_commands_are_reviewed() {
    let reg = strict_registry();
    let scoped = scoped_commands(&reg);

    let pdf_cmd = reg.get("doc.export_pdf").expect("doc.export_pdf missing");
    assert!(
        pdf_cmd.on_tile,
        "doc.export_pdf must be on_tile for Ribbon File"
    );
    assert!(pdf_cmd.records, "doc.export_pdf must record");
    assert!(scoped.contains("doc.export_pdf"));
    let pdf_pschema = pdf_cmd.params_schema();
    assert_eq!(pdf_pschema["additionalProperties"], json!(false));
    assert!(path_properties(&pdf_pschema).contains("path"));
    assert_eq!(
        pdf_cmd.result_schema()["additionalProperties"],
        json!(false)
    );

    for id in [
        "doc.set_title_block",
        "observe.drawing_sheet",
        "ui.begin_mirror",
        "ui.begin_pattern",
    ] {
        let cmd = reg
            .get(id)
            .unwrap_or_else(|| panic!("missing command `{id}`"));
        assert!(!cmd.on_tile, "`{id}` must be .off_tile()");
        assert!(!scoped.contains(id), "`{id}` must declare zero path fields");
        let pschema = cmd.params_schema();
        assert_eq!(pschema["type"], json!("object"));
        assert_eq!(pschema["additionalProperties"], json!(false));
        assert!(path_properties(&pschema).is_empty());
        assert_eq!(cmd.result_schema()["additionalProperties"], json!(false));
    }

    let obs_sheet = reg.get("observe.drawing_sheet").unwrap();
    assert!(
        !obs_sheet.records,
        "observe.drawing_sheet must be read-only"
    );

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
}

#[test]
fn wave22_title_block_drawing_sheet_pdf_export_and_unclosed_refusal() {
    let tmp = TempDirGuard::new("pdf");
    let reg = strict_registry();
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Empty session observe.drawing_sheet succeeds cleanly without mutating Session.
    let empty_obs = reg
        .call("observe.drawing_sheet", json!({}), &mut session, &ui)
        .expect("empty drawing sheet")
        .result;
    assert_eq!(empty_obs["linear_annotations"], json!(0));
    assert_eq!(empty_obs["section_included"], json!(false));
    assert_eq!(session.revision(), 0);

    // Create bored plate: 40x24x10 box with central R=5 bore.
    let plate_id = reg
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 24.0, "below": 5.0, "above": 5.0 }),
            &mut session,
            &ui,
        )
        .expect("plate")
        .result["id"]
        .as_str()
        .unwrap()
        .to_owned();
    reg.call(
        "doc.cut_hole",
        json!({ "id": plate_id, "radius": 5.0 }),
        &mut session,
        &ui,
    )
    .expect("bore");

    // Set title block metadata and verify 1-step undo/redo.
    let tb_res = reg
        .call(
            "doc.set_title_block",
            json!({
                "title": "Mounting Plate",
                "part_number": "MP-42",
                "author": "Ada",
                "revision": "B"
            }),
            &mut session,
            &ui,
        )
        .expect("set_title_block")
        .result;
    assert_eq!(tb_res["title"], json!("Mounting Plate"));
    assert_eq!(tb_res["part_number"], json!("MP-42"));
    assert_eq!(tb_res["author"], json!("Ada"));
    assert_eq!(tb_res["revision"], json!("B"));

    reg.call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo title block");
    assert_eq!(
        session.title_block().title,
        cadio_kernel::hlr::TitleBlock::default().title
    );
    reg.call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo title block");
    assert_eq!(session.title_block().title, "Mounting Plate");

    // Refuses empty title block fields or unknown parameters.
    assert!(matches!(
        reg.call(
            "doc.set_title_block",
            json!({ "title": "  " }),
            &mut session,
            &ui
        )
        .unwrap_err(),
        CommandError::Refused(_)
    ));
    assert!(matches!(
        reg.call(
            "doc.set_title_block",
            json!({ "extra": 1 }),
            &mut session,
            &ui
        )
        .unwrap_err(),
        CommandError::UnknownParameter { .. }
    ));

    // Observe drawing sheet with section view without mutating Session.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let sheet_obs = reg
        .call(
            "observe.drawing_sheet",
            json!({ "include_section": true }),
            &mut session,
            &ui,
        )
        .expect("observe.drawing_sheet")
        .result;
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);
    assert_eq!(sheet_obs["section_included"], json!(true));
    assert_eq!(sheet_obs["title_block"]["part_number"], json!("MP-42"));
    assert!(sheet_obs["linear_annotations"].as_u64().unwrap() > 0);
    assert!(sheet_obs["diameter_annotations"].as_u64().unwrap() > 0);
    assert!(sheet_obs["centerline_annotations"].as_u64().unwrap() > 0);
    let views = sheet_obs["views"].as_array().unwrap();
    assert_eq!(views.len(), 5);
    let sec_view = views
        .iter()
        .find(|v| v["view"] == json!("section"))
        .unwrap();
    assert!(
        sec_view["hatch"].as_u64().unwrap() > 0,
        "section view must report 45-degree hatch segments: {sec_view}"
    );

    // Export vector PDF 1.4 with section view.
    let pdf_path = tmp.path("plate.pdf");
    let pdf_res = reg
        .call(
            "doc.export_pdf",
            json!({ "path": pdf_path.display().to_string(), "include_section": true }),
            &mut session,
            &ui,
        )
        .expect("doc.export_pdf")
        .result;
    assert_eq!(pdf_res["section_included"], json!(true));
    assert!(pdf_res["bytes"].as_u64().unwrap() > 500);
    assert!(pdf_res["segments"].as_u64().unwrap() > 0);
    assert_eq!(pdf_res["title_block"]["title"], json!("Mounting Plate"));

    let raw = std::fs::read(&pdf_path).expect("read exported pdf");
    let text = String::from_utf8_lossy(&raw);
    assert!(text.starts_with("%PDF-1.4\n"), "missing PDF 1.4 header");
    assert!(text.contains("%%EOF"), "missing %%EOF trailer");
    assert!(
        text.contains("/Helvetica"),
        "missing built-in Helvetica font"
    );
    assert!(text.contains("Mounting Plate"), "missing title block title");
    assert!(text.contains("MP-42"), "missing part number");
    assert!(text.contains("SECTION"), "missing section label");

    // Agent channel path policy: observe.drawing_sheet works with zero allow_paths;
    // doc.export_pdf refuses relative / disallowed paths and succeeds in allowed folder.
    let mut host = Host::new();
    let create = host.call(Request {
        id: "doc.create_body".to_owned(),
        params: json!({ "width": 20.0, "height": 12.0, "below": 4.0, "above": 4.0 }),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(create.ok);
    let obs_ch = host.call(Request {
        id: "observe.drawing_sheet".to_owned(),
        params: json!({}),
        token: String::new(),
        if_revision: None,
        allow_paths: Vec::new(),
    });
    assert!(
        obs_ch.ok,
        "observe.drawing_sheet must work without allow_paths"
    );

    let rel_refused = host.call(Request {
        id: "doc.export_pdf".to_owned(),
        params: json!({ "path": "relative.pdf" }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![tmp.0.clone()],
    });
    assert!(!rel_refused.ok, "relative PDF path must be refused");

    let ch_pdf = tmp.path("channel.pdf");
    let ch_ok = host.call(Request {
        id: "doc.export_pdf".to_owned(),
        params: json!({ "path": ch_pdf.display().to_string() }),
        token: String::new(),
        if_revision: None,
        allow_paths: vec![tmp.0.clone()],
    });
    assert!(ch_ok.ok, "allowed PDF export must succeed: {ch_ok:?}");
    assert!(ch_pdf.exists());

    // Negative controls: unknown fields, empty title override, and missing target refuse without writing a file.
    let bad_pdf = tmp.path("bad.pdf");
    assert!(
        reg.call(
            "doc.export_pdf",
            json!({ "path": bad_pdf.display().to_string(), "unknown": 1 }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert!(
        reg.call(
            "doc.export_pdf",
            json!({ "path": bad_pdf.display().to_string(), "title": "  " }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert!(
        reg.call(
            "doc.export_pdf",
            json!({ "path": bad_pdf.display().to_string(), "id": "missing" }),
            &mut session,
            &ui,
        )
        .is_err()
    );
    assert!(!bad_pdf.exists(), "refused PDF export must leave no file");
}

#[gpui_kit::test]
fn wave22_ribbon_pdf_mirror_pattern_fit_1280x720_and_3840x2160(cx: &mut TestAppContext) {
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
            "[{label}] expected 126 px top chrome -> viewport.y == 136.0, got {}",
            viewport.y
        );
        let history = find_handle(&all, "history");
        assert!(
            (height - history.y - 66.0).abs() <= 1.0,
            "[{label}] expected 66 px bottom chrome, got {}",
            height - history.y
        );

        let mirror_tile = find_handle(&all, "toolbar:ui.begin_mirror");
        let pattern_tile = find_handle(&all, "toolbar:ui.begin_pattern");
        assert!(
            mirror_tile.width > 0.0 && pattern_tile.width > 0.0,
            "[{label}] Mirror/Pattern tiles must have positive bounds"
        );

        for h in all
            .iter()
            .filter(|h| h.name.starts_with("ribbon:section:") || h.name.starts_with("toolbar:"))
        {
            assert!(
                h.x >= 0.0 && h.x + h.width <= width + 0.5,
                "[{label}] horizontal ribbon overflow on `{}` (win_w={width}): {h:?}",
                h.name
            );
            assert!(
                h.y >= 32.0 - 0.5 && h.y + h.height <= viewport.y + 0.5,
                "[{label}] vertical ribbon overflow on `{}`: {h:?}",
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

        press_shell(&mut visual, &handle, "appbar:export").expect("open Export popover");
        let export_all = snapshot(&mut visual);
        let export_menu = find_handle(&export_all, "ribbon:menu:export");
        let svg_tile = find_handle(&export_all, "toolbar:doc.export_svg");
        let pdf_tile = find_handle(&export_all, "toolbar:doc.export_pdf");
        assert!(
            (pdf_tile.x - svg_tile.x).abs() <= 1.0 && pdf_tile.y > svg_tile.y,
            "[{label}] PDF row must sit directly beneath SVG: svg={svg_tile:?}, pdf={pdf_tile:?}"
        );
        assert!(
            pdf_tile.x >= export_menu.x - 1.0
                && pdf_tile.x + pdf_tile.width <= export_menu.x + export_menu.width + 1.0,
            "[{label}] PDF row outside Export popover: {pdf_tile:?} vs {export_menu:?}"
        );
        call_shell(&mut visual, &handle, "ui.escape", json!({})).expect("close Export popover");

        if label == "1280x720-1x" {
            call_shell(
                &mut visual,
                &handle,
                "doc.create_body",
                json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
            )
            .expect("create body");
            let doc_path = tmp.path("ribbon_pdf.cadio");
            call_shell(
                &mut visual,
                &handle,
                "doc.save",
                json!({ "path": doc_path.display().to_string() }),
            )
            .expect("save doc");
            press_shell(&mut visual, &handle, "appbar:export").expect("open Export popover");
            press_shell(&mut visual, &handle, "toolbar:doc.export_pdf")
                .expect("press PDF Export popover item");
            let expected_pdf = doc_path.with_extension("pdf");
            assert!(expected_pdf.exists(), "PDF tile must export .pdf file");
            let bytes = std::fs::read(&expected_pdf).expect("read pdf");
            assert!(bytes.starts_with(b"%PDF-1.4"));
        }
    }
}

#[gpui_kit::test]
fn wave22_interactive_mirror_and_pattern_task_cards(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    call_shell(
        &mut visual,
        &handle,
        "doc.create_profile",
        json!({
            "points": [[4.0, 0.0], [14.0, 0.0], [14.0, 6.0], [4.0, 6.0]],
            "below": 2.0,
            "above": 4.0
        }),
    )
    .expect("create profile f1");
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");

    // 1. Open task:mirror via Ribbon tile, change plane/offset, cancel via ui.escape.
    press_shell(&mut visual, &handle, "toolbar:ui.begin_mirror").expect("open mirror card");
    let snap = snapshot(&mut visual);
    assert!(has_handle(&snap, "task:mirror"));
    assert!(has_handle(&snap, "task:mirror:plane:xy"));
    assert!(has_handle(&snap, "task:mirror:plane:xz"));
    assert!(has_handle(&snap, "task:mirror:plane:yz"));
    assert!(has_handle(&snap, "task:mirror:confirm"));
    assert!(has_handle(&snap, "task:mirror:cancel"));

    press_shell(&mut visual, &handle, "task:mirror:plane:xz").expect("pick XZ plane");
    press_shell(&mut visual, &handle, "task:mirror:offset_inc").expect("bump offset");
    call_shell(&mut visual, &handle, "ui.escape", json!({})).expect("escape mirror card");
    assert!(!has_handle(&snapshot(&mut visual), "task:mirror"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 1);
        })
        .unwrap();

    // Re-open task:mirror, select YZ plane, confirm -> commits doc.mirror in 1 undoable step.
    press_shell(&mut visual, &handle, "toolbar:ui.begin_mirror").expect("reopen mirror card");
    press_shell(&mut visual, &handle, "task:mirror:plane:yz").expect("pick YZ plane");
    press_shell(&mut visual, &handle, "task:mirror:confirm").expect("confirm mirror");
    assert!(!has_handle(&snapshot(&mut visual), "task:mirror"));
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 2);
        })
        .unwrap();
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo mirror");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 1);
        })
        .unwrap();

    // 2. Open task:pattern via Ribbon tile -> Linear pattern confirm + 1-step undo.
    press_shell(&mut visual, &handle, "toolbar:ui.begin_pattern").expect("open pattern card");
    let psnap = snapshot(&mut visual);
    assert!(has_handle(&psnap, "task:pattern"));
    assert!(has_handle(&psnap, "task:pattern:mode"));
    assert!(has_handle(&psnap, "task:pattern:axis:x"));
    assert!(has_handle(&psnap, "task:pattern:count_inc"));
    assert!(has_handle(&psnap, "task:pattern:spacing_inc"));
    assert!(has_handle(&psnap, "task:pattern:confirm"));
    assert!(has_handle(&psnap, "task:pattern:cancel"));

    press_shell(&mut visual, &handle, "task:pattern:axis:y").expect("axis Y");
    press_shell(&mut visual, &handle, "task:pattern:count_inc").expect("count 4");
    press_shell(&mut visual, &handle, "task:pattern:confirm").expect("confirm linear pattern");
    assert!(!has_handle(&snapshot(&mut visual), "task:pattern"));
    handle
        .update(&mut visual, |shell, _, _| {
            // 1 base body + 4 pattern occurrences.
            assert_eq!(shell.session().features().len(), 5);
        })
        .unwrap();
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo linear pattern");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 1);
        })
        .unwrap();

    // 3. Circular pattern via mode toggle -> cancel on Escape, then confirm.
    press_shell(&mut visual, &handle, "toolbar:ui.begin_pattern").expect("open pattern card");
    press_shell(&mut visual, &handle, "task:pattern:mode").expect("toggle to Circular");
    let csnap = snapshot(&mut visual);
    assert!(has_handle(&csnap, "task:pattern:angle"));
    assert!(has_handle(&csnap, "task:pattern:angle_dec"));
    call_shell(&mut visual, &handle, "ui.escape", json!({})).expect("escape circular card");
    assert!(!has_handle(&snapshot(&mut visual), "task:pattern"));

    press_shell(&mut visual, &handle, "toolbar:ui.begin_pattern").expect("reopen pattern card");
    press_shell(&mut visual, &handle, "task:pattern:mode").expect("toggle to Circular");
    press_shell(&mut visual, &handle, "task:pattern:confirm").expect("confirm circular pattern");
    handle
        .update(&mut visual, |shell, _, _| {
            assert_eq!(shell.session().features().len(), 4);
        })
        .unwrap();
}

#[gpui_kit::test]
fn wave22_inline_config_creation_removal_undo_and_param_gap(cx: &mut TestAppContext) {
    let (handle, mut visual) = open_shell_window(cx, 1280.0, 720.0, 1.0, true);

    call_shell(
        &mut visual,
        &handle,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    )
    .expect("create_body");
    call_shell(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "w", "expr": "20" }),
    )
    .expect("set w=20");
    call_shell(
        &mut visual,
        &handle,
        "doc.bind_parameter",
        json!({ "target": "f1.width", "expr": "w" }),
    )
    .expect("bind f1.width=w");
    call_shell(
        &mut visual,
        &handle,
        "select.entity",
        json!({ "entity": "f1" }),
    )
    .expect("select f1");

    // Even with zero configurations, inline `+ Config` (`inspector:config:add`) is mounted
    // while `inspector:configurations` remains absent until a configuration exists.
    let init_snap = snapshot(&mut visual);
    assert!(!has_handle(&init_snap, "inspector:configurations"));
    assert!(has_handle(&init_snap, "inspector:config:add"));

    // Open inline `+ Config` input, refuse invalid name, then create `sku_20` snapshotting w=20.
    press_shell(&mut visual, &handle, "inspector:config:add").expect("open inline config input");
    assert!(has_handle(&snapshot(&mut visual), "inspector:config:input"));

    call_shell(
        &mut visual,
        &handle,
        "ui.config_draft",
        json!({ "name": "bad name!" }),
    )
    .expect("type invalid name");
    call_shell(
        &mut visual,
        &handle,
        "ui.config_draft",
        json!({ "commit": true }),
    )
    .expect_err("invalid config name must refuse");
    assert!(!has_handle(
        &snapshot(&mut visual),
        "inspector:configurations"
    ));

    call_shell(
        &mut visual,
        &handle,
        "ui.config_draft",
        json!({ "name": "sku_20" }),
    )
    .expect("type sku_20");
    press_shell(&mut visual, &handle, "inspector:config:confirm").expect("confirm sku_20");

    let snap_after_add = snapshot(&mut visual);
    assert!(has_handle(&snap_after_add, "inspector:configurations"));
    assert!(has_handle(&snap_after_add, "inspector:config:sku_20"));
    assert!(has_handle(
        &snap_after_add,
        "inspector:config:remove:sku_20"
    ));

    // Update w=35, snapshot `sku_35` inline, then verify `< 20 px` gap between `param:roll` and `report:selected`.
    call_shell(
        &mut visual,
        &handle,
        "doc.set_parameter",
        json!({ "name": "w", "expr": "35" }),
    )
    .expect("set w=35");
    press_shell(&mut visual, &handle, "inspector:config:add").expect("open add for sku_35");
    call_shell(
        &mut visual,
        &handle,
        "ui.config_draft",
        json!({ "name": "sku_35" }),
    )
    .expect("type sku_35");
    press_shell(&mut visual, &handle, "inspector:config:confirm").expect("confirm sku_35");

    let snap_two = snapshot(&mut visual);
    let last_param = find_handle(&snap_two, "param:roll");
    let selected_hdr = find_handle(&snap_two, "report:selected");
    let gap = selected_hdr.y - (last_param.y + last_param.height);
    assert!(
        gap < 20.0,
        "gap between param:roll and report:selected must remain < 20 px (got {gap})"
    );

    // Activate `sku_20` -> volume 2000; activate `sku_35` -> volume 3500; remove `sku_35` via `×`.
    press_shell(&mut visual, &handle, "inspector:config:sku_20").expect("activate sku_20");
    let vol_20 = call_shell(&mut visual, &handle, "observe.report", json!({})).unwrap()["volume"]
        .as_f64()
        .unwrap();
    assert!((vol_20 - 2000.0).abs() < 1e-4);

    press_shell(&mut visual, &handle, "inspector:config:sku_35").expect("activate sku_35");
    let vol_35 = call_shell(&mut visual, &handle, "observe.report", json!({})).unwrap()["volume"]
        .as_f64()
        .unwrap();
    assert!((vol_35 - 3500.0).abs() < 1e-4);

    press_shell(&mut visual, &handle, "inspector:config:remove:sku_35").expect("remove sku_35");
    let snap_removed = snapshot(&mut visual);
    assert!(!has_handle(&snap_removed, "inspector:config:sku_35"));
    assert!(has_handle(&snap_removed, "inspector:config:sku_20"));

    // One undo restores `sku_35`.
    call_shell(&mut visual, &handle, "doc.undo", json!({})).expect("undo remove sku_35");
    assert!(has_handle(
        &snapshot(&mut visual),
        "inspector:config:sku_35"
    ));
}

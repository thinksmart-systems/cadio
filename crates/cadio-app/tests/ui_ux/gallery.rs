//! Gallery example replay and Start Surface real-click parity tests.

use std::path::{Path, PathBuf};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::{
    HandleInfo, ParamCheck, Registry, Session, UiSnapshot, builtin, plan, program,
};
use cadio_model::Document;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use serde_json::{Value, json};

const GALLERY_FILES: &[(&str, &str)] = &[
    ("l_bracket", "l_bracket.cadio"),
    ("bolted_flange", "bolted_flange.cadio"),
    ("heatsink_housing", "heatsink_housing.cadio"),
    ("stepped_shaft", "stepped_shaft.cadio"),
    ("hinge_assembly", "hinge_assembly.cadio"),
    ("nema17_mount", "nema17_mount.cadio"),
];

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(prefix: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "cadio-gallery-{prefix}-{}-{nanos}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn gallery_path(file: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("gallery")
        .join(file)
        .canonicalize()
        .unwrap_or_else(|err| panic!("missing gallery file `{file}`: {err}"))
}

fn open_window(
    app_cx: &mut TestAppContext,
    width: f32,
    height: f32,
    dark: bool,
    recovery: bool,
) -> (gpui_kit::WindowHandle<Shell>, VisualTestContext) {
    let handle = app_cx.open_window(size(px(width), px(height)), |window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        let mut shell = Shell::with_dark_and_recovery(dark, recovery, window, cx);
        shell.set_frame_pump(false);
        shell.report_scale(1.0);
        shell
    });
    let mut visual = VisualTestContext::from_window(handle.into(), app_cx);
    let focus = handle
        .update(&mut visual, |shell, _, _| shell.focus_handle())
        .expect("shell focus");
    visual.update(|window, cx| {
        window.focus(&focus, cx);
        window.render_frame(cx);
    });
    (handle, visual)
}

fn frame(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.render_frame(cx));
}

fn call(
    visual: &mut VisualTestContext,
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
    frame(visual);
    out
}

fn snapshot(visual: &mut VisualTestContext) -> Vec<HandleInfo> {
    visual.update(|_, cx| handles::snapshot(cx))
}

fn find_handle(all: &[HandleInfo], name: &str) -> HandleInfo {
    all.iter()
        .find(|h| h.name == name)
        .unwrap_or_else(|| panic!("missing handle `{name}`"))
        .clone()
}

fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|h| h.name == name)
}

fn boxes_overlap(a: &HandleInfo, b: &HandleInfo) -> bool {
    a.x < b.x + b.width - 0.5
        && a.x + a.width > b.x + 0.5
        && a.y < b.y + b.height - 0.5
        && a.y + a.height > b.y + 0.5
}

fn click_handle(visual: &mut VisualTestContext, name: &str) {
    let all = snapshot(visual);
    let target = find_handle(&all, name);
    let pt = point(
        px(target.x + target.width * 0.5),
        px(target.y + target.height * 0.5),
    );
    let mods = Modifiers::default();
    visual.simulate_mouse_down(pt, MouseButton::Left, mods);
    visual.simulate_mouse_up(pt, MouseButton::Left, mods);
    frame(visual);
}

#[test]
fn gallery_examples_parse_replay_deterministically_and_build_valid_geometry() {
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let tmp = TempDirGuard::new("replay");

    for (slug, file) in GALLERY_FILES {
        let path = gallery_path(file);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("read `{}`: {err}", path.display()));
        let doc = Document::parse(&text)
            .unwrap_or_else(|err| panic!("parse `{slug}` ({}): {err}", path.display()));
        assert_eq!(doc.id.as_str(), "document");
        assert!(
            !doc.program.is_empty(),
            "gallery `{slug}` must contain program records"
        );

        let report_a = plan::run_program(&text);
        assert!(
            report_a.ok,
            "gallery `{slug}` headless replay failed: {report_a:?}"
        );
        let report_b = plan::run_program(&text);
        assert!(report_b.ok);

        program::with_data_dir(&tmp.0, || {
            let mut session_a = Session::new();
            let ui = UiSnapshot::default();
            let opened = registry
                .call(
                    "doc.open",
                    json!({ "path": path.to_string_lossy() }),
                    &mut session_a,
                    &ui,
                )
                .unwrap_or_else(|err| panic!("doc.open `{slug}` failed: {err}"));
            assert_eq!(
                opened.result["dirty"],
                json!(false),
                "gallery `{slug}` doc.open result must report dirty=false"
            );
            assert!(
                opened.warnings.is_empty(),
                "gallery `{slug}` must open without warnings: {:?}",
                opened.warnings
            );
            assert!(
                !session_a.features().is_empty(),
                "gallery `{slug}` must contain features"
            );

            let mut session_b = Session::new();
            registry
                .call(
                    "doc.open",
                    json!({ "path": path.to_string_lossy() }),
                    &mut session_b,
                    &ui,
                )
                .expect("second doc.open");

            let ids_a: Vec<&str> = session_a.features().iter().map(|f| f.id.as_str()).collect();
            let ids_b: Vec<&str> = session_b.features().iter().map(|f| f.id.as_str()).collect();
            assert_eq!(
                ids_a, ids_b,
                "gallery `{slug}` feature IDs must be deterministic"
            );

            let rep_a = registry
                .call("observe.report", json!({}), &mut session_a, &ui)
                .expect("observe.report a")
                .result;
            let rep_b = registry
                .call("observe.report", json!({}), &mut session_b, &ui)
                .expect("observe.report b")
                .result;
            assert_eq!(
                rep_a, rep_b,
                "gallery `{slug}` report must be deterministic"
            );

            let bodies = rep_a["bodies"].as_u64().unwrap_or(0);
            let vol = rep_a["volume"].as_f64().unwrap_or(0.0);
            assert!(bodies > 0, "gallery `{slug}` must build at least one body");
            assert!(
                vol.is_finite() && vol > 0.0,
                "gallery `{slug}` must build valid positive volume, got {vol}"
            );
        });
    }
}

#[gpui_kit::test]
fn start_surface_gallery_renders_in_bounds_and_opens_on_click_and_press(
    app_cx: &mut TestAppContext,
) {
    let tmp = TempDirGuard::new("ui");
    program::with_data_dir(&tmp.0, || {
        // Check Dark & Light themes at 1280x720 for bounds, zero clipping, and zero button overlap.
        for dark in [true, false] {
            let (_h, mut v) = open_window(app_cx, 1280.0, 720.0, dark, false);
            let all = snapshot(&mut v);
            let vp = find_handle(&all, "viewport");
            let start = find_handle(&all, "start");

            assert!(
                start.x >= vp.x - 0.5
                    && start.y >= vp.y - 0.5
                    && start.x + start.width <= vp.x + vp.width + 0.5
                    && start.y + start.height <= vp.y + vp.height + 0.5,
                "start card out of viewport bounds (dark={dark}): start={start:?} vp={vp:?}"
            );

            let mut buttons = Vec::with_capacity(GALLERY_FILES.len());
            for (slug, _) in GALLERY_FILES {
                let handle_name = format!("start:gallery:{slug}");
                let btn = find_handle(&all, &handle_name);
                assert!(
                    btn.width > 10.0 && btn.height > 10.0,
                    "gallery button `{handle_name}` collapsed: {btn:?}"
                );
                assert!(
                    btn.x >= start.x - 0.5
                        && btn.y >= start.y - 0.5
                        && btn.x + btn.width <= start.x + start.width + 0.5
                        && btn.y + btn.height <= start.y + start.height + 0.5,
                    "gallery button `{handle_name}` clipped outside start card: btn={btn:?} start={start:?}"
                );
                assert!(
                    btn.x >= vp.x - 0.5
                        && btn.y >= vp.y - 0.5
                        && btn.x + btn.width <= vp.x + vp.width + 0.5
                        && btn.y + btn.height <= vp.y + vp.height + 0.5,
                    "gallery button `{handle_name}` clipped outside viewport: btn={btn:?} vp={vp:?}"
                );
                buttons.push(btn);
            }
            for i in 0..buttons.len() {
                for j in (i + 1)..buttons.len() {
                    assert!(
                        !boxes_overlap(&buttons[i], &buttons[j]),
                        "gallery buttons overlap: {:?} vs {:?}",
                        buttons[i],
                        buttons[j]
                    );
                }
            }
        }

        // Real GPUI mouse click vs `system.press` parity for every gallery item.
        let (handle, mut visual) = open_window(app_cx, 1280.0, 720.0, true, false);
        for (slug, file) in GALLERY_FILES {
            let handle_name = format!("start:gallery:{slug}");
            assert!(
                has_handle(&snapshot(&mut visual), &handle_name),
                "missing `{handle_name}` on Start Surface"
            );

            // 1. Real mouse click opens the gallery model cleanly.
            click_handle(&mut visual, &handle_name);
            let after_click = snapshot(&mut visual);
            assert!(
                !has_handle(&after_click, "start"),
                "start surface must dismiss after clicking `{handle_name}`"
            );
            assert!(
                !has_handle(&after_click, "start:refusal"),
                "clicking `{handle_name}` must not trigger start:refusal"
            );
            assert!(
                !has_handle(&after_click, "confirm"),
                "clicking `{handle_name}` must not trigger confirm bar"
            );
            let (click_path, has_pending) = handle
                .update(&mut visual, |s, _, _| {
                    (
                        s.session().path().map(str::to_owned),
                        s.session().pending().is_some(),
                    )
                })
                .expect("session state");
            assert!(
                click_path.as_deref().is_some_and(|p| p.ends_with(file)),
                "clicked `{handle_name}` opened unexpected path: {click_path:?}"
            );
            assert!(!has_pending, "opened `{slug}` must have no pending feature");
            let click_report = call(&mut visual, &handle, "observe.report", json!({}))
                .expect("observe.report after click");
            assert!(
                click_report["volume"].as_f64().unwrap_or(0.0) > 0.0,
                "clicked `{slug}` volume must be > 0"
            );

            // 2. Reset to new empty document and compare against `system.press`.
            call(&mut visual, &handle, "doc.new", json!({ "discard": true }))
                .expect("doc.new between gallery checks");
            assert!(has_handle(&snapshot(&mut visual), &handle_name));
            call(
                &mut visual,
                &handle,
                "system.press",
                json!({ "name": handle_name }),
            )
            .expect("system.press gallery button");
            let press_report = call(&mut visual, &handle, "observe.report", json!({}))
                .expect("observe.report after press");
            assert_eq!(
                click_report, press_report,
                "real click and system.press must produce identical report for `{slug}`"
            );

            call(&mut visual, &handle, "doc.new", json!({ "discard": true }))
                .expect("reset after gallery item");
        }
    });
}

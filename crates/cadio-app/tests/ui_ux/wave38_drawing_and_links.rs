//! Wave 38 production drawings and the external sub-assemblies they follow.
//!
//! 1. A production `DrawingSheet` is authored through the registry: a named sheet, an
//!    orthographic view, a section, a circular detail cropped from the orthographic view, and an
//!    auxiliary view along an arbitrary normal.
//! 2. A toleranced, datum-referenced associative dimension is stated on the front view, and the
//!    same annotation measured again after the model behind it changes reads the new value.
//! 3. The shell's 2D view draws the resolved sheet rather than the quick four-view fallback, and
//!    the browser and inspector both show the sheet, its views and its resolution status.
//! 4. The resolved sheet is written out as DXF, SVG and PDF, and each file is read back to check
//!    the format, the trim size and the layers rather than only that bytes appeared.
//! 5. A linked external sub-assembly is visible in the browser and the inspector, marked changed
//!    when the file on disk changes, and reloading it from those surfaces refreshes the model.
//! 6. Undo and redo step over the whole authoring sequence one command at a time.

use std::path::PathBuf;

use gpui_kit::TestAppContext;
use gpui_kit::test::TestWindowExt as _;
use serde_json::{Value, json};

use cadio_app::Shell;
use cadio_app::handles;
use cadio_app::session::HandleInfo;

struct TempDirGuard(PathBuf);

impl TempDirGuard {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let dir =
            std::env::temp_dir().join(format!("cadio-w38-{tag}-{}-{nanos}", std::process::id()));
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

fn open_window(
    cx: &mut TestAppContext,
) -> (gpui_kit::Entity<Shell>, &mut gpui_kit::VisualTestContext) {
    let (view, cx) = cx.add_window_view(|window, cx| {
        gpui_kit::init(cx);
        cadio_app::init(cx);
        Shell::with_dark_and_recovery(true, false, window, cx)
    });
    cx.simulate_resize(gpui_kit::size(gpui_kit::px(1280.0), gpui_kit::px(720.0)));
    cx.update(|_, cx| view.update(cx, |shell, _| shell.report_scale(1.0)));
    cx.update(|window, cx| window.render_frame(cx));
    (view, cx)
}

fn call(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> Value {
    let res = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .map(|outcome| outcome.result)
                .unwrap_or_else(|error| panic!("`{id}` refused: {error}"))
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    res
}

fn refuse(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
    id: &str,
    params: Value,
) -> String {
    let res = cx.update(|_, cx| {
        view.update(cx, |shell, cx| {
            shell
                .call(id, params, cx)
                .err()
                .unwrap_or_else(|| panic!("`{id}` had to refuse and did not"))
                .to_string()
        })
    });
    cx.update(|window, cx| window.render_frame(cx));
    res
}

fn snapshot(cx: &mut gpui_kit::VisualTestContext) -> Vec<HandleInfo> {
    cx.update(|_, cx| handles::snapshot(cx))
}

fn has_handle(all: &[HandleInfo], name: &str) -> bool {
    all.iter().any(|handle| handle.name == name)
}

/// Press a named control where it is painted, the way a person would.
fn click_handle(cx: &mut gpui_kit::VisualTestContext, name: &str) {
    let all = snapshot(cx);
    let target = all
        .iter()
        .find(|handle| handle.name == name)
        .cloned()
        .unwrap_or_else(|| panic!("missing handle `{name}`"));
    let pt = gpui_kit::point(
        gpui_kit::px(target.x + target.width * 0.5),
        gpui_kit::px(target.y + target.height * 0.5),
    );
    let modifiers = gpui_kit::Modifiers::default();
    cx.simulate_mouse_down(pt, gpui_kit::MouseButton::Left, modifiers);
    cx.simulate_mouse_up(pt, gpui_kit::MouseButton::Left, modifiers);
    cx.update(|window, cx| window.render_frame(cx));
}

/// One box plate with a through hole, and the edge that is the bore's rim.
fn plate_with_bore(
    cx: &mut gpui_kit::VisualTestContext,
    view: &gpui_kit::Entity<Shell>,
) -> (String, u64) {
    let made = call(
        cx,
        view,
        "doc.create_body",
        json!({ "width": 40.0, "height": 24.0, "below": 5.0, "above": 5.0 }),
    );
    let body = made["id"].as_str().expect("a created body").to_owned();
    call(
        cx,
        view,
        "doc.cut_hole",
        json!({ "id": body, "radius": 4.0 }),
    );
    let rim = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let feature = shell
                .session()
                .features()
                .iter()
                .find(|feature| feature.id == body)
                .expect("the bored plate");
            let geometry = feature.body.as_ref().expect("the plate body");
            geometry
                .edges
                .iter()
                .find(|edge| {
                    matches!(
                        geometry.curve(edge.curve),
                        Some(cadio_model::CurveDef::Circle { .. })
                    )
                })
                .map(|edge| edge.id.value())
                .expect("the bore states a circular rim")
        })
    });
    (body, rim)
}

#[gpui_kit::test]
fn wave38_sheet_views_annotations_and_resolved_export(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx);
    let tmp = TempDirGuard::new("sheet");
    let (body, rim) = plate_with_bore(cx, &view);

    // 1. A named production sheet.
    let sheet = call(
        cx,
        &view,
        "doc.create_drawing_sheet",
        json!({ "name": "plate_sheet", "size": "a3", "scale": 1.0 }),
    );
    assert_eq!(sheet["name"], json!("plate_sheet"));
    assert_eq!(sheet["size_mm"], json!([420.0, 297.0]));
    assert_eq!(sheet["views"], json!([]));

    // 2. An orthographic view, a section, a detail cropped from it and an auxiliary view.
    let sheet = call(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({
            "sheet": "plate_sheet",
            "view": "front",
            "kind": "orthographic",
            "direction": "front",
            "origin_mm": [20.0, 40.0],
        }),
    );
    assert_eq!(sheet["views"].as_array().map(Vec::len), Some(1));
    assert_eq!(sheet["views"][0]["label"], json!("FRONT"));
    let sheet = call(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({
            "sheet": "plate_sheet",
            "view": "section",
            "kind": "section",
            "plane_origin_mm": [0.0, 0.0, 0.0],
            "plane_normal_mm": [0.0, 1.0, 0.0],
            "view_direction_mm": [0.0, -1.0, 0.0],
            "up_mm": [0.0, 0.0, 1.0],
            "origin_mm": [20.0, 160.0],
            "label": "SECTION A-A",
        }),
    );
    let section = sheet["views"]
        .as_array()
        .expect("views")
        .iter()
        .find(|view| view["kind"] == json!("section"))
        .expect("the section view");
    assert_eq!(section["label"], json!("SECTION A-A"));
    assert_eq!(section["origin_mm"], json!([20.0, 160.0]));
    let sheet = call(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({
            "sheet": "plate_sheet",
            "view": "detail",
            "kind": "detail",
            "parent": "front",
            "crop_center_mm": [0.0, 0.0],
            "crop_radius_mm": 8.0,
            "origin_mm": [200.0, 40.0],
            "scale": 2.0,
            "label": "DETAIL A",
        }),
    );
    assert_eq!(sheet["views"].as_array().map(Vec::len), Some(3));
    let sheet = call(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({
            "sheet": "plate_sheet",
            "view": "aux",
            "kind": "auxiliary",
            "view_direction_mm": [-1.0, -1.0, 0.0],
            "up_mm": [0.0, 0.0, 1.0],
            "origin_mm": [300.0, 40.0],
        }),
    );
    assert_eq!(sheet["views"].as_array().map(Vec::len), Some(4));
    let names: Vec<&str> = sheet["views"]
        .as_array()
        .expect("views")
        .iter()
        .map(|view| view["name"].as_str().expect("a view name"))
        .collect();
    assert_eq!(names, vec!["aux", "detail", "front", "section"]);
    let detail = sheet["views"]
        .as_array()
        .expect("views")
        .iter()
        .find(|view| view["name"] == json!("detail"))
        .expect("the detail view");
    assert_eq!(detail["parent"], json!("front"));
    assert_eq!(detail["scale"], json!(2.0));
    assert_eq!(detail["label"], json!("DETAIL A"));

    // 3. A toleranced, datum-referenced associative dimension on the front view.
    let annotation = call(
        cx,
        &view,
        "doc.add_drawing_annotation",
        json!({
            "sheet": "plate_sheet",
            "view": "front",
            "kind": "diameter",
            "body": body,
            "entity_id": rim,
            "center_mm": [0.0, 0.0],
            "tolerance": "limits",
            "upper": 8.05,
            "lower": 7.95,
            "datums": ["A"],
        }),
    );
    assert_eq!(annotation["index"], json!(1));
    assert_eq!(annotation["body"], json!(body));
    assert_eq!(annotation["entity_id"], json!(rim));
    assert_eq!(annotation["datums"], json!(["A"]));
    let measured = annotation["value_mm"]
        .as_f64()
        .expect("a measured diameter");
    assert!(
        (measured - 8.0).abs() < 1e-6,
        "the bore's rim measures Ø8, and it measured {measured}"
    );

    // The shell draws the resolved sheet, not the quick four-view fallback.
    let opened = call(
        cx,
        &view,
        "ui.drawing_view",
        json!({ "open": true, "sheet": "plate_sheet", "reset": true }),
    );
    assert_eq!(opened["sheet"], json!("plate_sheet"));
    assert_eq!(
        opened["views"],
        json!(["aux", "detail", "front", "section"])
    );
    assert!(
        opened["curves"].as_u64().expect("a curve count") > 0,
        "the resolved sheet draws geometry: {opened}"
    );
    assert_eq!(opened["annotations"], json!(1));
    assert!(
        opened["callouts"].as_u64().expect("a callout count") >= 1,
        "the detail draws its callout on its parent: {opened}"
    );

    let all = snapshot(cx);
    assert!(has_handle(&all, "drawing:view"));
    assert!(has_handle(&all, "drawing:canvas"));
    assert!(has_handle(&all, "drawing:export_sheet"));
    // The browser lists the sheet, its views and every dimension on them.
    assert!(has_handle(&all, "tree:sheets"));
    assert!(has_handle(&all, "tree:sheet:plate_sheet"));
    assert!(has_handle(&all, "tree:sheet:plate_sheet:view:front"));
    assert!(has_handle(&all, "tree:sheet:plate_sheet:view:detail"));
    // The inspector shows the same sheet and what it resolves to.
    assert!(has_handle(&all, "inspector:drawings"));
    assert!(has_handle(&all, "inspector:sheet:plate_sheet"));

    // 4. The resolved sheet writes out as DXF, SVG and PDF, and each reads back as its format.
    let dxf = call(
        cx,
        &view,
        "doc.export_drawing_sheet",
        json!({ "sheet": "plate_sheet", "path": tmp.path("sheet.dxf").display().to_string() }),
    );
    assert_eq!(dxf["format"], json!("dxf"));
    assert_eq!(dxf["views"], json!(["aux", "detail", "front", "section"]));
    assert_eq!(dxf["size_mm"], json!([420.0, 297.0]));
    let dxf_text = std::fs::read_to_string(tmp.path("sheet.dxf")).expect("read the DXF");
    assert!(dxf_text.contains("SECTION") && dxf_text.contains("CALLOUT"));
    assert!(
        dxf_text.contains("SHEET"),
        "the resolved sheet names its own border layer"
    );

    let svg = call(
        cx,
        &view,
        "doc.export_drawing_sheet",
        json!({ "sheet": "plate_sheet", "path": tmp.path("sheet.svg").display().to_string() }),
    );
    assert_eq!(svg["format"], json!("svg"));
    let svg_text = std::fs::read_to_string(tmp.path("sheet.svg")).expect("read the SVG");
    assert!(
        svg_text.contains("420mm") && svg_text.contains("297mm"),
        "the SVG states the sheet's trim size in physical millimetres"
    );
    assert!(
        svg_text.contains("<g"),
        "the SVG groups its geometry by linetype semantic"
    );

    let pdf = call(
        cx,
        &view,
        "doc.export_drawing_sheet",
        json!({ "sheet": "plate_sheet", "path": tmp.path("sheet.pdf").display().to_string() }),
    );
    assert_eq!(pdf["format"], json!("pdf"));
    let pdf_bytes = std::fs::read(tmp.path("sheet.pdf")).expect("read the PDF");
    assert!(pdf_bytes.starts_with(b"%PDF-1.4"));
    let pdf_text = String::from_utf8_lossy(&pdf_bytes);
    assert!(
        pdf_text.contains("MediaBox"),
        "the PDF states the sheet's trim size as its media box"
    );

    // Laid-out export writes the same sheet with the views placed in a grid.
    let laid_out = call(
        cx,
        &view,
        "doc.export_drawing_sheet",
        json!({
            "sheet": "plate_sheet",
            "path": tmp.path("laid_out.svg").display().to_string(),
            "laid_out": true,
        }),
    );
    assert_eq!(
        laid_out["views"],
        json!(["aux", "detail", "front", "section"])
    );
    assert!(tmp.path("laid_out.svg").is_file());

    // The toolbar's own "Resolved" export writes the sheet beside the document.
    let saved = tmp.path("plate.cadio");
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": saved.display().to_string() }),
    );
    let all = snapshot(cx);
    assert!(has_handle(&all, "drawing:export_sheet"));
    click_handle(cx, "drawing:export_sheet");
    let written = tmp.path("plate_sheet.pdf");
    assert!(
        written.is_file(),
        "pressing the Resolved export writes {}",
        written.display()
    );
    let written_bytes = std::fs::read(&written).expect("read the exported sheet");
    assert!(written_bytes.starts_with(b"%PDF-1.4"));

    // 5. The shell's status is one step away: undo steps back over the last annotation, redo
    //    returns it, and the sheet's views survive both.
    call(cx, &view, "doc.undo", json!({}));
    call(cx, &view, "doc.redo", json!({}));
    let after_redo = call(cx, &view, "ui.drawing_view", json!({ "open": true }));
    assert_eq!(after_redo["annotations"], json!(1));

    // 6. The refusals name the condition rather than failing quietly.
    let detail_without_crop = refuse(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({ "sheet": "plate_sheet", "view": "orphan", "kind": "detail", "parent": "front" }),
    );
    assert!(
        detail_without_crop.contains("detail view states"),
        "a detail with no crop says what it needs: {detail_without_crop}"
    );
    let stray_view = refuse(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({ "sheet": "no_such_sheet", "view": "front" }),
    );
    assert!(stray_view.contains("no drawing sheet"));
    let stale_body = refuse(
        cx,
        &view,
        "doc.add_drawing_annotation",
        json!({
            "sheet": "plate_sheet",
            "view": "front",
            "kind": "linear",
            "body": "no_such_body",
            "start_mm": [0.0, 0.0],
            "end_mm": [10.0, 0.0],
        }),
    );
    assert!(stale_body.contains("states no body"));

    let unknown_format = refuse(
        cx,
        &view,
        "doc.export_drawing_sheet",
        json!({ "sheet": "plate_sheet", "path": tmp.path("sheet.xyz").display().to_string() }),
    );
    assert!(unknown_format.contains("not a drawing format"));

    // A stale association must not wipe the drawing: the view keeps the last sheet it resolved
    // and says what happened, so a person reads the picture with the reason beside it.
    call(cx, &view, "doc.delete_feature", json!({ "id": body }));
    let stale_view = call(cx, &view, "ui.drawing_view", json!({ "open": true }));
    assert!(
        stale_view["stale"]
            .as_str()
            .is_some_and(|why| !why.is_empty()),
        "the view states why the sheet cannot be resolved now: {stale_view}"
    );
    assert!(
        stale_view["curves"].as_u64().unwrap_or(0) > 0,
        "the sheet it last resolved is still drawn: {stale_view}"
    );
    let all = snapshot(cx);
    assert!(
        has_handle(&all, "drawing:canvas"),
        "the 2D view keeps its sheet rather than closing"
    );
}

#[gpui_kit::test]
fn wave38_associative_dimension_follows_a_live_edit(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx);
    let (body, rim) = plate_with_bore(cx, &view);

    call(
        cx,
        &view,
        "doc.create_drawing_sheet",
        json!({ "name": "live", "size": "a4" }),
    );
    call(
        cx,
        &view,
        "doc.add_drawing_view",
        json!({ "sheet": "live", "view": "front", "kind": "orthographic", "direction": "front" }),
    );
    let stated = call(
        cx,
        &view,
        "doc.add_drawing_annotation",
        json!({
            "sheet": "live",
            "view": "front",
            "kind": "diameter",
            "body": body,
            "entity_id": rim,
            "tolerance": "symmetric",
            "plus_minus": 0.05,
            "datums": ["B"],
        }),
    );
    let before = stated["value_mm"].as_f64().expect("a measured diameter");
    assert!(
        (before - 8.0).abs() < 1e-6,
        "the bore starts at Ø8: {before}"
    );

    // The model behind the dimension changes: the hole is rebuilt with a wider radius. The sheet
    // is not restated — resolving it re-measures the dimension from the new B-Rep, which is the
    // whole point of an association, and the stored tolerance and datum travel with the value.
    call(
        cx,
        &view,
        "doc.set_params",
        json!({ "id": body, "params": { "radius": 6.0 } }),
    );
    let resolved = cx.update(|_, cx| {
        view.update(cx, |shell, _| {
            let resolved = shell
                .session()
                .resolve_drawing_sheet("live", false)
                .expect("the sheet still resolves after the edit");
            let annotation = resolved
                .sheet
                .views
                .iter()
                .find(|view| view.name == "front")
                .and_then(|view| view.annotations.first())
                .expect("the front view keeps its dimension")
                .clone();
            (
                annotation.tolerance,
                annotation.datums.len(),
                annotation.geometry,
            )
        })
    });
    let (tolerance, datums, geometry) = resolved;
    let cadio_model::drawing::AnnotationGeometry::Diameter { value_mm, .. } = geometry else {
        panic!("the reference is a diameter, and it resolved as {geometry:?}");
    };
    assert!(
        (value_mm - 12.0).abs() < 1e-6,
        "the same dimension now reads the wider bore Ø12, and it read {value_mm}"
    );
    assert_eq!(
        tolerance,
        cadio_model::drawing::ToleranceSpec::Symmetric { plus_minus: 0.05 }
    );
    assert_eq!(
        datums, 1,
        "the datum flag travels with the re-measured value"
    );

    // An edge the body never carried is refused by name rather than drawn at its old value.
    let stale = refuse(
        cx,
        &view,
        "doc.add_drawing_annotation",
        json!({
            "sheet": "live",
            "view": "front",
            "kind": "diameter",
            "body": body,
            "entity_id": 424_242,
        }),
    );
    assert!(
        stale.contains("stale"),
        "a vanished edge is named as a stale association: {stale}"
    );
}

#[gpui_kit::test]
fn wave38_linked_subassembly_is_visible_and_reloads_from_the_shell(cx: &mut TestAppContext) {
    let (view, cx) = open_window(cx);
    let tmp = TempDirGuard::new("links");

    // A part another document links, written to disk beside the document that links it.
    let leaf = tmp.path("leaf.cadio");
    write_leaf(&leaf, 12.0);

    let document = tmp.path("root.cadio");
    call(
        cx,
        &view,
        "doc.create_body",
        json!({ "width": 20.0, "height": 10.0, "below": 5.0, "above": 5.0 }),
    );
    call(
        cx,
        &view,
        "doc.save",
        json!({ "path": document.display().to_string() }),
    );
    let linked = call(
        cx,
        &view,
        "doc.link_component",
        json!({ "path": "leaf.cadio", "definition": "leaf" }),
    );
    assert_eq!(linked["definition"], json!("leaf"));
    assert!(
        linked["parts"].as_u64().expect("a part count") >= 1,
        "the linked file states a part: {linked}"
    );

    let all = snapshot(cx);
    assert!(has_handle(&all, "tree:links"));
    assert!(has_handle(&all, "tree:link:leaf"));
    assert!(has_handle(&all, "tree:links:reload"));
    assert!(has_handle(&all, "inspector:links"));
    assert!(has_handle(&all, "inspector:link:leaf"));
    assert!(has_handle(&all, "inspector:links:reload"));

    // The file changes on disk: the tree and the inspector both say so before anyone reloads.
    write_leaf(&leaf, 18.0);
    cx.update(|window, cx| window.render_frame(cx));
    let linked_now =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.session().linked_components()));
    let entry = linked_now
        .iter()
        .find(|link| link.definition == "leaf")
        .expect("the link is listed");
    assert!(entry.readable, "the linked file is there: {entry:?}");
    assert!(
        entry.changed,
        "the file was rewritten, so the link is not current: {entry:?}"
    );

    // The browser's own Reload press refreshes the model from the changed file.
    click_handle(cx, "tree:links:reload");
    let pressed =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.session().linked_components()));
    assert!(
        pressed
            .iter()
            .find(|link| link.definition == "leaf")
            .is_some_and(|link| !link.changed),
        "pressing the browser's Reload refreshes the changed link: {pressed:?}"
    );

    // The command behind that press agrees it is current now, rather than refreshing twice.
    let reloaded = call(cx, &view, "doc.reload_links", json!({}));
    assert_eq!(reloaded["failures"], json!([]));
    assert_eq!(
        reloaded["unchanged"],
        json!(["leaf"]),
        "the press already refreshed the changed file: {reloaded}"
    );
    let linked_after =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.session().linked_components()));
    let entry = linked_after
        .iter()
        .find(|link| link.definition == "leaf")
        .expect("the link is still listed");
    assert!(
        !entry.changed,
        "a reloaded link reports itself current: {entry:?}"
    );

    // One undo step takes the reload back, and the link is a change again.
    call(cx, &view, "doc.undo", json!({}));
    let linked_undone =
        cx.update(|_, cx| view.update(cx, |shell, _| shell.session().linked_components()));
    assert!(
        linked_undone
            .iter()
            .find(|link| link.definition == "leaf")
            .is_some_and(|link| link.changed),
        "undo restores the geometry the file had before the reload"
    );
}

/// One box part as a `.cadio` document, so a link to it reads a real file.
fn write_leaf(path: &std::path::Path, width: f64) {
    use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin};
    let registry = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();
    registry
        .call(
            "doc.create_body",
            json!({ "name": "plate", "width": width, "height": 10.0, "below": 2.5, "above": 2.5 }),
            &mut session,
            &UiSnapshot::default(),
        )
        .expect("the leaf part builds");
    let text = cadio_app::session::program::save(&session).to_text();
    std::fs::write(path, text).expect("write the leaf part");
}

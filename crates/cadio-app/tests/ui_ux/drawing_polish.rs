//! Track 2A-3 native 2D drawing workbench UI tests:
//! - Live parameter edit (`160 mm -> 195 mm`) updates broken shaft true dimension & BOM balloons
//!   identically to exported SVG
//! - Deleting a ballooned occurrence surfaces an explicit refusal banner naming the missing
//!   occurrence rather than rendering a stale or misnumbered balloon

use crate::{native_gestures::Mounted, tab_contract::TempDirGuard};
use cadio_app::shell_nsh::state::Workbench;
use cadio_model::CurveDef;
use serde_json::{Value, json};

fn call(app: &mut Mounted, id: &str, p: Value) -> Value {
    app.call(id, p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

fn refuse(app: &mut Mounted, id: &str, p: Value) -> String {
    app.call(id, p).unwrap_err().to_string()
}

fn long_x_edge(app: &Mounted, feature_id: &str, expected_len: f64) -> u64 {
    let shell = app.state.borrow();
    let feature = shell
        .session()
        .features()
        .iter()
        .find(|f| f.id == feature_id)
        .expect("feature");
    let body = feature.body.as_ref().expect("body");
    body.edges
        .iter()
        .find_map(|edge| {
            let CurveDef::Line {
                direction, length, ..
            } = body.curve(edge.curve)?
            else {
                return None;
            };
            (((direction.x * *length).abs() - expected_len).abs() <= 1e-3)
                .then_some(edge.id.value())
        })
        .expect("long straight edge")
}

#[test]
fn interactive_drawing_workbench_updates_break_dimension_live_and_refuses_deleted_balloon_target() {
    let data = TempDirGuard::new("drawing-polish-ui");
    cadio_app::session::program::with_data_dir(&data.0, || {
        let app = &mut Mounted::sized(Workbench::new(), 1280., 720.);
        let tmp = TempDirGuard::new("drawing-polish-export");

        // Build a 160.0 mm shaft/beam (x in [-80, 80]) + a collar occurrence so we have an
        // assembly with BOM rows and a scalar width parameter we can edit live.
        let shaft_def = call(
            app,
            "doc.create_body",
            json!({
                "name": "shaft_beam",
                "width": 160.0,
                "height": 20.0,
                "below": 10.0,
                "above": 10.0,
            }),
        )["id"]
            .as_str()
            .expect("shaft_def")
            .to_owned();
        let collar_def = call(
            app,
            "doc.create_body",
            json!({ "name": "collar", "width": 24.0, "height": 24.0, "below": 14.0, "above": 14.0 }),
        )["id"]
            .as_str()
            .expect("collar_def")
            .to_owned();
        call(
            app,
            "doc.set_hidden",
            json!({ "id": shaft_def, "hidden": true }),
        );
        call(
            app,
            "doc.set_hidden",
            json!({ "id": collar_def, "hidden": true }),
        );

        let shaft_occ = call(
            app,
            "doc.occurrence",
            json!({ "definition": shaft_def, "x": 0.0, "y": 0.0, "z": 0.0 }),
        )["id"]
            .as_str()
            .expect("shaft_occ")
            .to_owned();
        let collar_occ = call(
            app,
            "doc.occurrence",
            json!({ "definition": collar_def, "x": -60.0, "y": 0.0, "z": 0.0 }),
        )["id"]
            .as_str()
            .expect("collar_occ")
            .to_owned();

        let edge_id = long_x_edge(app, &shaft_occ, 160.0);

        call(
            app,
            "doc.create_drawing_sheet",
            json!({ "name": "workshop", "size": "a3" }),
        );
        call(
            app,
            "doc.add_drawing_view",
            json!({
                "sheet": "workshop",
                "view": "front",
                "kind": "orthographic",
                "direction": "front",
                "origin_mm": [140.0, 90.0],
            }),
        );
        call(
            app,
            "doc.add_drawing_annotation",
            json!({
                "sheet": "workshop",
                "view": "front",
                "kind": "linear",
                "body": shaft_occ,
                "entity_id": edge_id,
                "start_mm": [-80.0, 10.0],
                "end_mm": [80.0, 10.0],
                "offset_mm": [0.0, 26.0],
            }),
        );
        call(
            app,
            "doc.add_drawing_break",
            json!({
                "sheet": "workshop",
                "view": "front",
                "orientation": "horizontal",
                "start_mm": -40.0,
                "end_mm": 40.0,
                "gap_mm": 8.0,
                "style": "s_curve",
            }),
        );
        call(
            app,
            "doc.add_drawing_balloons",
            json!({
                "sheet": "workshop",
                "view": "front",
                "occurrences": [&shaft_occ, &collar_occ],
            }),
        );

        // Open the native 2D drawing workbench.
        let opened = call(
            app,
            "ui.drawing_view",
            json!({ "open": true, "sheet": "workshop", "reset": true }),
        );
        assert_eq!(opened["sheet"], json!("workshop"));
        assert_eq!(opened["annotations"], json!(3));

        let exported_before = tmp.0.join("workshop_160.svg");
        call(
            app,
            "doc.export_drawing_sheet",
            json!({ "sheet": "workshop", "path": exported_before.display().to_string() }),
        );
        let svg_initial = std::fs::read_to_string(&exported_before).expect("read 160mm SVG");
        assert!(svg_initial.contains("<g id=\"bom-balloons\""));
        assert!(svg_initial.contains("<g id=\"callout\""));
        assert!(svg_initial.contains(">160.00<"));
        assert!(!svg_initial.contains(">88.00<"));
        assert!(svg_initial.contains(">1</text>"));
        assert!(svg_initial.contains(">2</text>"));

        // Edit the shaft length parameter from 160.0 mm to 195.0 mm while the sheet is open.
        call(
            app,
            "doc.set_params",
            json!({
                "id": shaft_def,
                "params": { "width": 195.0 }
            }),
        );

        let refreshed = call(app, "ui.drawing_view", json!({ "open": true }));
        assert_eq!(refreshed["sheet"], json!("workshop"));
        assert!(refreshed.get("stale").is_none());

        // Exported SVG sheet reflects the live 195.00 mm unshortened B-Rep length, break strokes,
        // and synchronized BOM balloons.
        let exported = tmp.0.join("workshop_195.svg");
        call(
            app,
            "doc.export_drawing_sheet",
            json!({ "sheet": "workshop", "path": exported.display().to_string() }),
        );
        let on_disk = std::fs::read_to_string(&exported).expect("read exported SVG");
        assert!(
            on_disk.contains(">195.00<"),
            "2D drawing updates live to true unshortened 195.00 mm length"
        );
        assert!(!on_disk.contains(">123.00<"));
        assert!(on_disk.contains("<g id=\"bom-balloons\""));
        assert!(on_disk.contains("<g id=\"callout\""));

        // Remove a ballooned occurrence while the drawing sheet is open: the workbench must surface
        // a clear refusal banner naming the missing occurrence rather than rendering a stale balloon.
        call(app, "doc.delete_feature", json!({ "id": collar_occ }));
        let stale_info = call(app, "ui.drawing_view", json!({ "open": true }));
        let stale_reason = stale_info["stale"]
            .as_str()
            .expect("stale refusal reason reported by ui.drawing_view");
        assert!(
            stale_reason.contains(&collar_occ),
            "refusal reason must name missing occurrence `{collar_occ}`: {stale_reason}"
        );
        assert!(
            app.text_count(&collar_occ) >= 1,
            "mounted 2D drawing workbench displays refusal banner naming `{collar_occ}`"
        );

        let export_err = refuse(
            app,
            "doc.export_drawing_sheet",
            json!({ "sheet": "workshop", "path": tmp.0.join("stale.svg").display().to_string() }),
        );
        assert!(
            export_err.contains(&collar_occ),
            "exporting stale balloon sheet refuses naming `{collar_occ}`: {export_err}"
        );
    });
}

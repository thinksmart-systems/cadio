use std::path::Path;

use cadio_app::agent::AgentCore;
use cadio_app::session::{HandleInfo, Registry, Session, UiSnapshot, builtin, program};
use cadio_exchange::step_text;
use cadio_kernel::{Limit, extrude};
use cadio_model::{Profile, Tolerance, Unit};
use serde_json::{Value, json};

use super::{SeedContext, SeedKind, call_core, ui_for_session};

pub(super) fn seed_session(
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
            crate::custom_feature_contracts::seed(registry, &mut session)
        }
        SeedKind::WithSheetMetal => {
            let base = run(
                "doc.sheet_base_flange",
                json!({
                    "width_mm": 100.0,
                    "height_mm": 50.0,
                    "thickness_mm": 2.0,
                    "k_factor": 0.40,
                    "inside_radius_mm": 3.0,
                    "name": "bracket"
                }),
            );
            ctx.body_id = base["id"].as_str().unwrap().to_owned();
            run(
                "doc.sheet_edge_flange",
                json!({
                    "id": ctx.body_id,
                    "bend_id": "b1",
                    "edge": "pos_x",
                    "angle_deg": 90.0,
                    "length_mm": 40.0
                }),
            );
        }
        SeedKind::WithSketch3D => {
            let sk = run("doc.create_sketch_3d", json!({ "name": "seed_sketch_3d" }));
            ctx.body_id = sk["id"].as_str().unwrap().to_owned();
            run(
                "sketch3d.add_line",
                json!({
                    "id": ctx.body_id,
                    "start": [0.0, 0.0, 0.0],
                    "end": [100.0, 0.0, 0.0]
                }),
            );
        }
        SeedKind::WithSubdSolid => {
            let s = 6.0_f64;
            let res = run(
                "doc.subd_to_nurbs",
                json!({
                    "name": "subd_seed",
                    "cage": {
                        "vertices": [
                            [-s, -s, -s], [s, -s, -s], [s, s, -s], [-s, s, -s],
                            [-s, -s,  s], [s, -s,  s], [s, s,  s], [-s, s,  s]
                        ],
                        "quads": [
                            [0, 3, 2, 1],
                            [4, 5, 6, 7],
                            [0, 1, 5, 4],
                            [1, 2, 6, 5],
                            [2, 3, 7, 6],
                            [3, 0, 4, 7]
                        ]
                    }
                }),
            );
            ctx.body_id = res["id"].as_str().unwrap().to_owned();
            let body = session
                .features()
                .iter()
                .find(|f| f.id == ctx.body_id)
                .and_then(|f| f.body.as_ref())
                .expect("subd body");
            let first_edge = body.edges[0].id;
            let adj = body.faces_of_edge(first_edge);
            assert!(adj.len() >= 2, "subd solid edge must have 2 adjacent faces");
            ctx.top_face_id = adj[0].value();
            ctx.pos_x_face_id = adj[1].value();
        }
        SeedKind::WithCamToolpath => {
            let b = run(
                "doc.create_body",
                json!({ "width": 40.0, "height": 30.0, "below": 5.0, "above": 10.0 }),
            );
            ctx.body_id = b["id"].as_str().unwrap().to_owned();
            let tp = run(
                "doc.generate_toolpath",
                json!({
                    "body_id": ctx.body_id,
                    "name": "seed_facing",
                    "tool": {
                        "tool_number": 1,
                        "kind": "flat_end_mill",
                        "diameter_mm": 6.0,
                        "flute_length_mm": 20.0,
                        "corner_radius_mm": 0.0,
                        "spindle_rpm": 12000.0,
                        "feed_mm_min": 800.0,
                        "plunge_mm_min": 250.0
                    },
                    "operation": {
                        "kind": "facing",
                        "stock_z_top_mm": 12.0,
                        "target_z_mm": 10.0,
                        "stepover_mm": 4.0,
                        "axial_depth_mm": 1.0
                    }
                }),
            );
            ctx.second_id = tp["id"].as_str().unwrap().to_owned();
            ctx.top_face_id = top_face_id(&session, &ctx.body_id);
            ctx.pos_x_face_id = face_id_by_normal(&session, &ctx.body_id, [1.0, 0.0, 0.0]);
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
pub(super) fn write_leaf_document(path: &Path, width: f64) {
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

pub(super) fn write_unsewn_six_face_step(path: &Path) {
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

pub(super) fn sample_dxf() -> &'static str {
    "0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n\
     0\nSECTION\n2\nENTITIES\n\
     0\nLWPOLYLINE\n8\n0\n90\n4\n70\n1\n\
     10\n0.0\n20\n0.0\n\
     10\n12.0\n20\n0.0\n\
     10\n12.0\n20\n8.0\n\
     10\n0.0\n20\n8.0\n\
     0\nENDSEC\n0\nEOF\n"
}

pub(super) fn sample_svg() -> &'static str {
    r#"<svg xmlns="http://www.w3.org/2000/svg" width="20mm" height="10mm" viewBox="0 0 20 10">
  <rect x="0" y="0" width="20" height="10" />
</svg>
"#
}

pub(super) fn write_fast_design_project(dir: &Path) {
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

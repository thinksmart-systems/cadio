//! End-to-end session & document-program tests for Wave 4 Track 4D multi-axis CAM
//! (`doc.generate_toolpath`, `doc.export_gcode`, read-only `observe.cam_verify`).

use std::fs;
use std::path::PathBuf;

use cadio_app::session::{ParamCheck, Registry, Session, UiSnapshot, builtin, program};
use cadio_model::{Sense, SurfaceDef};
use serde_json::json;

struct TempGcodeDir(PathBuf);

impl TempGcodeDir {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "cadio-w4d-cam-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self(dir)
    }
}

impl Drop for TempGcodeDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_top_face_id(session: &Session, body_id: &str) -> u64 {
    let feat = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .expect("feature");
    let body = feat.body.as_ref().expect("body");
    for shell in &body.shells {
        for face in &shell.faces {
            if let Some(SurfaceDef::Plane { normal, .. }) = body.surfaces.get(face.surface.0) {
                let outward = match face.sense {
                    Sense::Forward => *normal,
                    Sense::Reversed => *normal * -1.0,
                };
                if outward.z > 0.999 {
                    return face.face_id().value();
                }
            }
        }
    }
    panic!("no +Z top face found");
}

fn find_hole_face_id(session: &Session, body_id: &str) -> u64 {
    let feat = session
        .features()
        .iter()
        .find(|f| f.id == body_id)
        .expect("feature");
    let body = feat.body.as_ref().expect("body");
    for shell in &body.shells {
        for face in &shell.faces {
            if matches!(
                body.surfaces.get(face.surface.0),
                Some(SurfaceDef::Cylinder { .. })
            ) {
                return face.face_id().value();
            }
        }
    }
    panic!("no cylindrical hole face found");
}

#[test]
fn cam_commands_persist_replay_verify_and_export_byte_identical_rs274_gcode() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // Create a 60 x 40 x 20 mm solid block (`z in [-10, +10]`) with an 8 mm through-hole.
    let b = reg
        .call(
            "doc.create_body",
            json!({ "width": 60.0, "height": 40.0, "below": 10.0, "above": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("create block");
    let b_id = b.result["id"].as_str().unwrap().to_owned();
    let h = reg
        .call(
            "doc.cut_hole",
            json!({ "id": b_id, "radius": 4.0 }),
            &mut session,
            &ui,
        )
        .expect("cut hole");
    let body_id = h.result["id"].as_str().unwrap().to_owned();
    let top_face = find_top_face_id(&session, &body_id);
    let hole_face = find_hole_face_id(&session, &body_id);

    let flat_tool = json!({
        "tool_number": 1,
        "kind": "flat_end_mill",
        "diameter_mm": 6.0,
        "flute_length_mm": 25.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 12000.0,
        "feed_mm_min": 800.0,
        "plunge_mm_min": 250.0
    });
    let ball_tool = json!({
        "tool_number": 2,
        "kind": "ball_end_mill",
        "diameter_mm": 8.0,
        "flute_length_mm": 25.0,
        "corner_radius_mm": 4.0,
        "spindle_rpm": 16000.0,
        "feed_mm_min": 1200.0,
        "plunge_mm_min": 300.0
    });
    let drill_tool = json!({
        "tool_number": 3,
        "kind": "drill",
        "diameter_mm": 6.0,
        "flute_length_mm": 30.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 3500.0,
        "feed_mm_min": 200.0,
        "plunge_mm_min": 200.0
    });

    // 1. Facing
    let tp1 = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Face Top",
                "tool": flat_tool,
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 12.0,
                    "target_z_mm": 10.0,
                    "stepover_mm": 4.0,
                    "axial_depth_mm": 1.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("facing toolpath");
    assert_eq!(tp1.result["gouge_count"], json!(0));

    // 2. Contour25D
    let tp2 = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Outer Contour",
                "tool": flat_tool,
                "operation": {
                    "kind": "contour_25d",
                    "profile_face_id": top_face,
                    "depth_mm": 10.0,
                    "axial_depth_mm": 5.0,
                    "climb": true
                }
            }),
            &mut session,
            &ui,
        )
        .expect("contour toolpath");
    assert_eq!(tp2.result["gouge_count"], json!(0));

    // 3. DrillCycle
    let tp3 = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Bore Drill",
                "tool": drill_tool,
                "operation": {
                    "kind": "drill_cycle",
                    "hole_face_ids": [hole_face],
                    "peck_depth_mm": 4.0,
                    "retract_z_mm": 12.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("drill toolpath");
    assert_eq!(tp3.result["gouge_count"], json!(0));

    // 4. BallEnd3Axis (`target_scallop_mm = 0.02`)
    let tp4 = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Ball Finish",
                "tool": ball_tool,
                "operation": {
                    "kind": "ball_end_3axis",
                    "target_face_ids": [top_face],
                    "target_scallop_mm": 0.02,
                    "step_along_mm": 5.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("ball end toolpath");
    assert_eq!(tp4.result["gouge_count"], json!(0));
    assert!(
        tp4.result["max_measured_scallop_mm"].as_f64().unwrap() <= 0.02,
        "scallop must stay <= 0.02 mm"
    );

    // 5. Read-only `observe.cam_verify` leaves document revision and undo history unchanged.
    let rev_before = session.revision();
    let undo_before = session.undo_depth();
    let verify = reg
        .call("observe.cam_verify", json!({}), &mut session, &ui)
        .expect("observe.cam_verify");
    assert_eq!(verify.result["verified_count"], json!(4));
    assert_eq!(verify.result["all_passed"], json!(true));
    assert_eq!(session.revision(), rev_before);
    assert_eq!(session.undo_depth(), undo_before);

    // 6. Two consecutive `doc.export_gcode` runs produce byte-identical pure-ASCII RS-274 G-code.
    let dir = TempGcodeDir::new("export");
    let out1 = dir.0.join("part_1.nc");
    let out2 = dir.0.join("part_2.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out1.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export gcode 1");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out2.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export gcode 2");
    let text1 = fs::read_to_string(&out1).expect("read gcode 1");
    let text2 = fs::read_to_string(&out2).expect("read gcode 2");
    assert_eq!(
        text1, text2,
        "consecutive RS-274 exports must be byte-identical"
    );
    assert!(text1.is_ascii());
    assert!(text1.starts_with("%\nO0001\n"));
    assert!(text1.contains("G21\n"));
    assert!(text1.contains("G90 G17 G40 G49 G80\n"));
    assert!(text1.contains("G94 G91.1 G98\n"));
    assert!(text1.contains("G83 "));
    assert!(text1.contains("G80\n"));
    assert!(text1.contains("M05\nM30\n%\n"));
    assert!(!text1.contains("-0.000"));

    // 7. `.cadio` save + replay reproduces identical toolpaths and identical RS-274 G-code.
    let saved = program::save(&session);
    let replayed = program::replay(&reg, &saved).expect("replay saved CAM document");
    assert_eq!(replayed.cam_toolpaths().len(), 4);
    let mut replayed_mut = replayed;
    let out_replayed = dir.0.join("replayed.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out_replayed.display().to_string(), "program_number": 1 }),
        &mut replayed_mut,
        &ui,
    )
    .expect("export replayed gcode");
    let text_replayed = fs::read_to_string(&out_replayed).expect("read replayed gcode");
    assert_eq!(
        text1, text_replayed,
        ".cadio replay must yield byte-identical G-code"
    );

    // 8. Gouging toolpath refuses atomically without mutating revision.
    let rev_pre_refusal = session.revision();
    let gouge_err = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "tool": flat_tool,
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 11.0,
                    "target_z_mm": 7.0,
                    "stepover_mm": 4.0,
                    "axial_depth_mm": 2.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect_err("gouging facing must refuse");
    assert!(
        gouge_err.to_string().contains("gouge"),
        "expected gouge diagnostic, got: {gouge_err}"
    );
    assert_eq!(session.revision(), rev_pre_refusal);

    // 9. Atomic undo removes last toolpath cleanly; redo restores it.
    let count_before_undo = session.cam_toolpaths().len();
    reg.call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo toolpath");
    assert_eq!(session.cam_toolpaths().len(), count_before_undo - 1);
    reg.call("doc.redo", json!({}), &mut session, &ui)
        .expect("redo toolpath");
    assert_eq!(session.cam_toolpaths().len(), count_before_undo);
}

#[test]
fn inch_document_cam_normalizes_geometry_to_mm_for_generation_verification_and_g20_export() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();
    session.set_units(cadio_model::Unit::Inch);

    // 2.0 x 1.0 x 1.0 inch solid block (`below = 0.5, above = 0.5` -> physical 50.8 x 25.4 x 25.4 mm,
    // top face at z = +0.5 in = +12.7 mm).
    let b = reg
        .call(
            "doc.create_body",
            json!({ "width": 2.0, "height": 1.0, "below": 0.5, "above": 0.5 }),
            &mut session,
            &ui,
        )
        .expect("create inch block");
    let body_id = b.result["id"].as_str().unwrap().to_owned();

    let flat_tool = json!({
        "tool_number": 1,
        "kind": "flat_end_mill",
        "diameter_mm": 10.0,
        "flute_length_mm": 25.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 10000.0,
        "feed_mm_min": 600.0,
        "plunge_mm_min": 200.0
    });

    // 1. Facing from 14.7 mm down to 12.7 mm (exact physical +0.5 in top face) succeeds with 0 gouges!
    let tp = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Inch Block Face",
                "tool": flat_tool,
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 14.7,
                    "target_z_mm": 12.7,
                    "stepover_mm": 6.0,
                    "axial_depth_mm": 1.0
                }
            }),
            &mut session,
            &ui,
        )
        .expect("inch document facing normalized to mm must succeed");
    assert_eq!(tp.result["gouge_count"], json!(0));

    // 2. Facing below +12.7 mm (e.g. target_z_mm = 10.0) must refuse with a real B-Rep gouge!
    let gouge_err = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "tool": flat_tool,
                "operation": {
                    "kind": "facing",
                    "stock_z_top_mm": 13.0,
                    "target_z_mm": 10.0,
                    "stepover_mm": 6.0,
                    "axial_depth_mm": 1.5
                }
            }),
            &mut session,
            &ui,
        )
        .expect_err("inch document facing below 12.7 mm top face must refuse");
    assert!(
        gouge_err.to_string().contains("gouge"),
        "expected gouge diagnostic on inch body, got: {gouge_err}"
    );

    // 3. Read-only `observe.cam_verify` re-normalizes inch body to mm identically and passes!
    let verify = reg
        .call("observe.cam_verify", json!({}), &mut session, &ui)
        .expect("observe.cam_verify on inch body");
    assert_eq!(verify.result["verified_count"], json!(1));
    assert_eq!(verify.result["all_passed"], json!(true));

    // 4. `doc.export_gcode` emits G20 inches with physical Z = 0.500 in and full +/-1.0 in X sweep!
    let dir = TempGcodeDir::new("inch");
    let out = dir.0.join("inch_part.nc");
    let exp = reg
        .call(
            "doc.export_gcode",
            json!({ "path": out.display().to_string(), "program_number": 20 }),
            &mut session,
            &ui,
        )
        .expect("export inch G20 gcode");
    assert_eq!(exp.result["unit"], json!("in"));
    let text = fs::read_to_string(&out).expect("read G20 gcode");
    assert!(text.contains("G20\n"), "expected G20 inch mode:\n{text}");
    assert!(
        text.contains("Z0.50000"),
        "expected Z0.50000 (12.7 mm / 25.4) in tolerance-preserving G20 output:\n{text}"
    );
    assert!(
        text.contains("X1.") && text.contains("X-1."),
        "expected physical +/-1.0+ inch X sweep in G20 output:\n{text}"
    );

    // 5. Save & replay preserves Unit::Inch and produces byte-identical G20 output.
    let saved = program::save(&session);
    let mut replayed = program::replay(&reg, &saved).expect("replay inch CAM doc");
    let out_replayed = dir.0.join("inch_replayed.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out_replayed.display().to_string(), "program_number": 20 }),
        &mut replayed,
        &ui,
    )
    .expect("export replayed inch gcode");
    let text_replayed = fs::read_to_string(&out_replayed).expect("read replayed G20");
    assert_eq!(text, text_replayed);

    // 6. Exporting a metric 20.0 mm top face (`z in [0, 20]` or `[-10, 10]` -> `z = 20 mm`) in
    //    `G20` inches preserves the `0.005 mm` gouge tolerance (`Z = 20 mm -> Z0.78740`, error 0.00004 mm).
    let mut mm_session = Session::new();
    let mb = reg
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 30.0, "below": 10.0, "above": 20.0 }),
            &mut mm_session,
            &ui,
        )
        .expect("create metric block with top at z=20");
    let mb_id = mb.result["id"].as_str().unwrap().to_owned();
    reg.call(
        "doc.generate_toolpath",
        json!({
            "body_id": mb_id,
            "name": "Face Z=20",
            "tool": flat_tool,
            "operation": {
                "kind": "facing",
                "stock_z_top_mm": 21.0,
                "target_z_mm": 20.0,
                "stepover_mm": 6.0,
                "axial_depth_mm": 1.0
            }
        }),
        &mut mm_session,
        &ui,
    )
    .expect("facing at z=20 mm");
    let g20_from_mm = dir.0.join("metric_as_g20.nc");
    reg.call(
        "doc.export_gcode",
        json!({
            "path": g20_from_mm.display().to_string(),
            "program_number": 21,
            "unit": "in"
        }),
        &mut mm_session,
        &ui,
    )
    .expect("G20 export of z=20 mm facing must pass quantized verification");
    let g20_text = fs::read_to_string(&g20_from_mm).expect("read metric_as_g20");
    assert!(
        g20_text.contains("Z0.78740"),
        "expected Z0.78740 (19.99996 mm, error 0.00004 mm <= 0.005 mm) in G20 output:\n{g20_text}"
    );
}

#[test]
fn export_gcode_refuses_stale_and_gouging_toolpaths_after_body_placement_change() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 60 x 40 x 20 mm block (`z in [-10, +10]`).
    let b = reg
        .call(
            "doc.create_body",
            json!({ "width": 60.0, "height": 40.0, "below": 10.0, "above": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("create block");
    let body_id = b.result["id"].as_str().unwrap().to_owned();

    let flat_tool = json!({
        "tool_number": 1,
        "kind": "flat_end_mill",
        "diameter_mm": 6.0,
        "flute_length_mm": 25.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 12000.0,
        "feed_mm_min": 800.0,
        "plunge_mm_min": 250.0
    });
    reg.call(
        "doc.generate_toolpath",
        json!({
            "body_id": body_id,
            "name": "Top Face",
            "tool": flat_tool,
            "operation": {
                "kind": "facing",
                "stock_z_top_mm": 12.0,
                "target_z_mm": 10.0,
                "stepover_mm": 4.0,
                "axial_depth_mm": 1.0
            }
        }),
        &mut session,
        &ui,
    )
    .expect("generate clean facing toolpath");

    // Baseline export succeeds while body matches toolpath.
    let dir = TempGcodeDir::new("stale_check");
    let fresh_out = dir.0.join("fresh.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": fresh_out.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export fresh gcode");
    let fresh_text = fs::read_to_string(&fresh_out).expect("read fresh gcode");

    // 1. Move the faced block UPWARD by +5 mm via `doc.place`: old facing passes at z=10 now cut
    //    strictly inside the relocated solid (`z in [-5, +15]`)!
    reg.call(
        "doc.place",
        json!({ "id": body_id, "x": 0.0, "y": 0.0, "z": 5.0 }),
        &mut session,
        &ui,
    )
    .expect("move block upward");

    let verify_gouge = reg
        .call("observe.cam_verify", json!({}), &mut session, &ui)
        .expect("observe.cam_verify after upward move");
    assert_eq!(verify_gouge.result["all_passed"], json!(false));
    assert_eq!(verify_gouge.result["entries"][0]["gouge_count"], json!(1));

    let gouge_out = dir.0.join("must_not_exist_gouge.nc");
    let gouge_export_err = reg
        .call(
            "doc.export_gcode",
            json!({ "path": gouge_out.display().to_string(), "program_number": 1 }),
            &mut session,
            &ui,
        )
        .expect_err("doc.export_gcode must refuse gouging toolpath after upward doc.place");
    assert!(
        gouge_export_err.to_string().contains("gouge"),
        "expected live gouge error on export, got: {gouge_export_err}"
    );
    assert!(
        !gouge_out.exists(),
        "refused G-code export must not create output file on disk"
    );

    // 2. Undo upward move and shift block SIDEWAYS by +100 mm: old facing passes cut empty air
    //    (0 gouges), yet are stale relative to the relocated body -> must still refuse export!
    reg.call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo upward move");
    reg.call(
        "doc.place",
        json!({ "id": body_id, "x": 100.0, "y": 0.0, "z": 0.0 }),
        &mut session,
        &ui,
    )
    .expect("move block sideways");

    let verify_stale = reg
        .call("observe.cam_verify", json!({}), &mut session, &ui)
        .expect("observe.cam_verify after sideways move");
    assert_eq!(verify_stale.result["all_passed"], json!(false));
    assert!(
        verify_stale.result["entries"][0]["failure_reason"]
            .as_str()
            .unwrap_or("")
            .contains("stale"),
        "expected stale reason from observe.cam_verify, got: {}",
        verify_stale.result
    );

    let stale_out = dir.0.join("must_not_exist_stale.nc");
    let stale_export_err = reg
        .call(
            "doc.export_gcode",
            json!({ "path": stale_out.display().to_string(), "program_number": 1 }),
            &mut session,
            &ui,
        )
        .expect_err("doc.export_gcode must refuse stale toolpath after sideways doc.place");
    assert!(
        stale_export_err.to_string().contains("stale"),
        "expected stale refusal on export, got: {stale_export_err}"
    );
    assert!(
        !stale_out.exists(),
        "refused stale G-code export must not create output file on disk"
    );

    // 3. Undo sideways move restores exact source geometry -> verify & export succeed identically.
    reg.call("doc.undo", json!({}), &mut session, &ui)
        .expect("undo sideways move");
    let verify_restored = reg
        .call("observe.cam_verify", json!({}), &mut session, &ui)
        .expect("observe.cam_verify after undo");
    assert_eq!(verify_restored.result["all_passed"], json!(true));

    let restored_out = dir.0.join("restored.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": restored_out.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export gcode after restoring body placement");
    assert_eq!(
        fresh_text,
        fs::read_to_string(&restored_out).expect("read restored gcode")
    );
}

#[test]
fn indexed_5axis_large_extent_gcode_export_preserves_angular_precision_and_verifies_emitted_transform()
 {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let ui = UiSnapshot::default();
    let mut session = Session::new();

    // 40 x 40 x 20 mm block (`z in [-10, +10]`) placed 1,000 mm away from world origin (`x in [980, 1020]`).
    let b = reg
        .call(
            "doc.create_body",
            json!({ "width": 40.0, "height": 40.0, "below": 10.0, "above": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("create offset block");
    let body_id = b.result["id"].as_str().unwrap().to_owned();
    reg.call(
        "doc.place",
        json!({ "id": body_id, "x": 1000.0, "y": 0.0, "z": 0.0 }),
        &mut session,
        &ui,
    )
    .expect("place block at x = 1000 mm");

    let tilt_rad = (-0.00049_f64).to_radians();
    let (s, c) = tilt_rad.sin_cos();
    let flat_tool = json!({
        "tool_number": 1,
        "kind": "flat_end_mill",
        "diameter_mm": 6.0,
        "flute_length_mm": 20.0,
        "corner_radius_mm": 0.0,
        "spindle_rpm": 12000.0,
        "feed_mm_min": 800.0,
        "plunge_mm_min": 250.0
    });

    // Generate indexed 5-axis facing tilted by -0.00049 deg around Y about origin [0, 0, 0]:
    // local top of block at x in [980, 1020] is <= 9.99162 mm, so target_z_mm = 9.992 clears cleanly
    // while rounding 0.00049 deg -> 0.000 deg would gouge the block by 0.008 mm (> 0.005 mm tol)!
    let tp = reg
        .call(
            "doc.generate_toolpath",
            json!({
                "body_id": body_id,
                "name": "Indexed 1000mm Face",
                "tool": flat_tool,
                "operation": {
                    "kind": "indexed_5axis",
                    "work_plane": {
                        "origin": [0.0, 0.0, 0.0],
                        "normal": [s, 0.0, c],
                        "x_axis": [c, 0.0, -s]
                    },
                    "rotary_axes": "ab",
                    "sub_operation": {
                        "kind": "facing",
                        "stock_z_top_mm": 10.992,
                        "target_z_mm": 9.992,
                        "stepover_mm": 4.0,
                        "axial_depth_mm": 1.0
                    }
                }
            }),
            &mut session,
            &ui,
        )
        .expect("indexed 5-axis facing at 1,000 mm offset must succeed");
    assert_eq!(tp.result["gouge_count"], json!(0));

    let dir = TempGcodeDir::new("indexed_1000mm");
    let out = dir.0.join("indexed_1000mm.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out.display().to_string(), "program_number": 55 }),
        &mut session,
        &ui,
    )
    .expect("export of 1,000 mm indexed 5-axis toolpath must preserve angular precision and pass quantized B-Rep verification");

    let text = fs::read_to_string(&out).expect("read exported 1000 mm indexed G-code");
    assert!(
        text.contains("B-0.00049"),
        "expected 5-decimal rotary B-0.00049 in 1,000 mm indexed G-code:\n{text}"
    );
    assert!(
        text.contains("J0.00049"),
        "expected 5-decimal G68.2 J0.00049 in 1,000 mm indexed G-code:\n{text}"
    );

    // Follow the indexed 5-axis toolpath with a standard non-indexed 3-axis facing operation and
    // export both together: `G69` MUST be followed by a safe rotary reset to zero BEFORE the
    // non-indexed facing toolpath executes!
    reg.call(
        "doc.generate_toolpath",
        json!({
            "body_id": body_id,
            "name": "Subsequent 3-Axis Face",
            "tool": flat_tool,
            "operation": {
                "kind": "facing",
                "stock_z_top_mm": 11.0,
                "target_z_mm": 10.0,
                "stepover_mm": 4.0,
                "axial_depth_mm": 1.0
            }
        }),
        &mut session,
        &ui,
    )
    .expect("subsequent non-indexed facing toolpath");

    let mixed_out = dir.0.join("indexed_then_3axis.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": mixed_out.display().to_string(), "program_number": 56 }),
        &mut session,
        &ui,
    )
    .expect("mixed indexed + 3-axis export must succeed");
    let mixed_text = fs::read_to_string(&mixed_out).expect("read mixed G-code");
    let mixed_lines: Vec<&str> = mixed_text.lines().collect();
    let g69_idx = mixed_lines
        .iter()
        .position(|&l| l == "G69")
        .expect("G69 after indexed op");
    let face_idx = mixed_lines
        .iter()
        .position(|l| l.contains("Subsequent 3-Axis Face"))
        .expect("subsequent 3-axis op header");
    assert_eq!(
        mixed_lines.get(g69_idx + 1),
        Some(&"G00 A0.00000 B0.00000"),
        "G69 must be followed by rotary reset to zero before non-indexed op:\n{mixed_text}"
    );
    assert!(g69_idx + 1 < face_idx);
}

#[test]
fn export_gcode_facing_op_has_zero_duplicate_consecutive_g00_lines() {
    let reg = Registry::new(builtin()).with_mode(ParamCheck::Strict);
    let mut session = Session::new();
    let ui = UiSnapshot::default();

    let created = reg
        .call(
            "doc.create_body",
            json!({ "name": "plate", "width": 40.0, "height": 30.0, "above": 10.0 }),
            &mut session,
            &ui,
        )
        .expect("create plate");
    let body_id = created.result["id"].as_str().unwrap().to_owned();

    reg.call(
        "doc.generate_toolpath",
        json!({
            "body_id": body_id,
            "name": "Top Facing",
            "tool": {
                "tool_number": 1,
                "kind": "flat_end_mill",
                "diameter_mm": 6.0,
                "flute_length_mm": 20.0,
                "spindle_rpm": 8000.0,
                "feed_mm_min": 600.0,
                "plunge_mm_min": 180.0
            },
            "operation": {
                "kind": "facing",
                "stock_z_top_mm": 11.0,
                "target_z_mm": 10.0,
                "stepover_mm": 4.0,
                "axial_depth_mm": 1.0
            }
        }),
        &mut session,
        &ui,
    )
    .expect("generate facing toolpath");

    let dir = TempGcodeDir::new("facing_dedup_g00");
    let out1 = dir.0.join("part_1.nc");
    let out2 = dir.0.join("part_2.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out1.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export part_1.nc");
    reg.call(
        "doc.export_gcode",
        json!({ "path": out2.display().to_string(), "program_number": 1 }),
        &mut session,
        &ui,
    )
    .expect("export part_2.nc");

    let text1 = fs::read_to_string(&out1).expect("read part_1.nc");
    let text2 = fs::read_to_string(&out2).expect("read part_2.nc");
    assert_eq!(text1, text2, "facing G-code export must be byte-identical");

    let lines: Vec<&str> = text1.lines().collect();
    for pair in lines.windows(2) {
        assert!(
            !(pair[0].starts_with("G00 ") && pair[0] == pair[1]),
            "doc.export_gcode emitted duplicate consecutive G00 line `{}`:\n{text1}",
            pair[0]
        );
    }
    let g00_count = lines.iter().filter(|l| l.starts_with("G00 ")).count();
    assert!(
        g00_count >= 2,
        "facing op must retain both opening rapid and safe clearance retract (got {g00_count}):\n{text1}"
    );
}

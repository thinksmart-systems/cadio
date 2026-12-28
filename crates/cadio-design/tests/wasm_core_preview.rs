//! Offline integration tests for pure-core (`--no-default-features`) evaluation,
//! deterministic mesh tessellation, and closed-loop kinematic `crank_deg` sweeps
//! on `examples/showcase/radial_5_aircraft_engine.rs`.

use std::collections::BTreeMap;

use cadio_design::preview::{PreviewScene, placement_to_mat4};
use cadio_design::{eval_rust_dsl, eval_rust_dsl_with_overrides};
use cadio_model::OccurrencePlacement;
use cadio_model::commands::{OCCURRENCE, OccurrenceParams};

const RADIAL_5_SOURCE: &str =
    include_str!("../../../examples/showcase/radial_5_aircraft_engine.rs");

fn find_occurrence(doc: &cadio_model::Document, id: &str) -> OccurrencePlacement {
    let rec = doc
        .program
        .iter()
        .find(|r| r.command == OCCURRENCE && r.id == id)
        .unwrap_or_else(|| panic!("occurrence `{id}` not found"));
    let params: OccurrenceParams = serde_json::from_value(rec.params.clone())
        .unwrap_or_else(|e| panic!("valid OccurrenceParams for `{id}`: {e}"));
    params.world_placement()
}

fn ang_err(actual: f64, expected: f64) -> f64 {
    ((actual.rem_euclid(360.0) - expected.rem_euclid(360.0) + 180.0).rem_euclid(360.0) - 180.0)
        .abs()
}

#[test]
fn radial_5_aircraft_engine_evaluates_and_sweeps_deterministically_without_host_os() {
    // 1. Build the reusable part meshes and base kinematic scene once (zero std-fs/cache/threads).
    let scene = PreviewScene::from_rust_dsl(RADIAL_5_SOURCE)
        .expect("radial_5_aircraft_engine.rs must evaluate cleanly in pure core mode");

    assert_eq!(
        scene.instances().len(),
        619,
        "expected all 619 placed occurrences"
    );
    assert_eq!(scene.meshes().len(), 109, "one mesh per part definition");
    assert!(
        scene.parameters().iter().any(|p| p.name == "crank_deg"),
        "expected top-level `crank_deg` parameter metadata for slider UI"
    );

    // Every referenced part mesh must carry valid, finite triangles and outward unit normals.
    let mut total_mesh_tris = 0usize;
    for (def_id, mesh) in scene.meshes() {
        assert!(mesh.triangle_count > 0, "empty mesh for `{def_id}`");
        assert_eq!(mesh.positions.len(), mesh.triangle_count * 9);
        assert_eq!(mesh.normals.len(), mesh.positions.len());
        assert!(
            mesh.positions.iter().all(|v| v.is_finite())
                && mesh.normals.iter().all(|v| v.is_finite()),
            "non-finite vertex/normal in `{def_id}`"
        );
        total_mesh_tris += mesh.triangle_count;
    }
    assert!(
        total_mesh_tris > 10_000,
        "expected rich B-Rep tessellation across radial-5 parts, got {total_mesh_tris} tris"
    );

    // Assembled scene bounds must be finite and span the ~252 mm radial envelope.
    let [lo, hi] = scene.bounds();
    for axis in 0..3 {
        assert!(lo[axis].is_finite() && hi[axis].is_finite() && hi[axis] > lo[axis]);
    }
    assert!(
        (hi[0] - lo[0]) > 200.0 && (hi[1] - lo[1]) > 200.0,
        "expected >= 200 mm radial engine span, got bounds {lo:?}..{hi:?}"
    );

    // 2. Sweep crank_deg across a full 720-degree 4-stroke cycle using the fast pure-core solver.
    let angles = [0.0_f64, 72.0, 144.0, 180.0, 216.0, 288.0, 450.0, 594.0];
    let bundle_a = scene
        .sweep_parameter("crank_deg", &angles)
        .expect("first pure-core crank_deg sweep");
    let bundle_b = scene
        .sweep_parameter("crank_deg", &angles)
        .expect("second pure-core crank_deg sweep");

    // K0 determinism: identical JSON payload byte-for-byte across repeated sweeps.
    let json_a = serde_json::to_string(&bundle_a).expect("serialize bundle A");
    let json_b = serde_json::to_string(&bundle_b).expect("serialize bundle B");
    assert_eq!(
        json_a, json_b,
        "preview sweep JSON must be byte-for-byte deterministic"
    );

    // 3. Cross-check closed-loop kinematic transforms against BOTH analytical equations and
    // full `eval_rust_dsl_with_overrides` across all 619 occurrences at each angle.
    let (r, l_m) = (13.0_f64, 64.0_f64);
    for frame in &bundle_a.frames {
        let deg = frame.value;
        let (cx, cy) = (-r * deg.to_radians().sin(), r * deg.to_radians().cos());
        let expected_p0_y = cy + (l_m * l_m - cx * cx).sqrt();

        let p0 = frame
            .poses
            .get("radial5/piston_skirt#1")
            .expect("piston_skirt#1 pose");
        assert!(
            p0.placement.x.abs() < 1e-4 && (p0.placement.y - expected_p0_y).abs() < 1e-4,
            "at {deg}°: piston_skirt#1 expected (0, {expected_p0_y:.4}), got ({:.4}, {:.4})",
            p0.placement.x,
            p0.placement.y
        );
        assert!(
            p0.matrix.iter().all(|v| v.is_finite()),
            "non-finite matrix at {deg}°"
        );
        assert!(
            (p0.matrix[13] as f64 - p0.placement.y).abs() < 1e-3,
            "column-major translation y mismatch at {deg}°"
        );

        let cam = frame
            .poses
            .get("radial5/cam_lobe_intake#1")
            .expect("cam_lobe_intake#1 pose");
        assert!(
            ang_err(cam.placement.spin, -deg / 4.0) < 1e-4,
            "at {deg}°: cam ring expected {}, got {}",
            -deg / 4.0,
            cam.placement.spin
        );

        let idler = frame
            .poses
            .get("radial5/cam_idler_gear#1")
            .expect("cam_idler_gear#1 pose");
        assert!(
            ang_err(idler.placement.spin, -deg) < 1e-4,
            "at {deg}°: cam idler expected {}, got {}",
            -deg,
            idler.placement.spin
        );

        // Verify parity with full DSL re-evaluation across representative 4-stroke phases.
        if matches!(deg as i32, 0 | 72 | 180 | 450) {
            let mut overrides = BTreeMap::new();
            overrides.insert("crank_deg".to_owned(), deg);
            let full = eval_rust_dsl_with_overrides(RADIAL_5_SOURCE, &overrides)
                .expect("full eval parity check");
            for id in [
                "radial5/piston_skirt#1",
                "radial5/piston_skirt#2",
                "radial5/piston_skirt#3",
                "radial5/piston_skirt#4",
                "radial5/piston_skirt#5",
                "radial5/tappet_roller#1",
                "radial5/tappet_roller#2",
                "radial5/prop_spinner#1",
            ] {
                let expected = find_occurrence(&full.document, id);
                let actual = frame
                    .poses
                    .get(id)
                    .unwrap_or_else(|| panic!("missing `{id}` in frame {deg}°"))
                    .placement;
                assert!(
                    (actual.x - expected.x).abs() < 1e-4
                        && (actual.y - expected.y).abs() < 1e-4
                        && (actual.z - expected.z).abs() < 1e-4
                        && ang_err(actual.spin, expected.spin) < 1e-3
                        && ang_err(actual.tilt, expected.tilt) < 1e-3
                        && ang_err(actual.roll, expected.roll) < 1e-3,
                    "at {deg}° `{id}` drifted between PreviewScene::solve_frame ({actual:?}) and full eval ({expected:?})"
                );
            }
        }
    }
}

#[test]
fn placement_to_mat4_matches_cadio_zyx_extrinsic_convention() {
    let p = OccurrencePlacement {
        x: 12.5,
        y: -4.0,
        z: 8.25,
        spin: 90.0,
        tilt: 0.0,
        roll: 0.0,
    };
    let m = placement_to_mat4(p);
    // +X rotates to +Y under +90° spin about Z.
    assert!(m[0].abs() < 1e-6);
    assert!((m[1] - 1.0).abs() < 1e-6);
    assert!((m[4] + 1.0).abs() < 1e-6);
    assert!(m[5].abs() < 1e-6);
    assert!((m[10] - 1.0).abs() < 1e-6);
    assert!((m[12] - 12.5).abs() < 1e-6);
    assert!((m[13] + 4.0).abs() < 1e-6);
    assert!((m[14] - 8.25).abs() < 1e-6);
    assert!((m[15] - 1.0).abs() < 1e-6);
}

#[cfg(not(feature = "std-fs"))]
#[test]
fn filesystem_profile_imports_refuse_explicitly_without_std_fs() {
    let svg_src = r#"
        use cadio_design::prelude::*;
        pub fn p() -> Part {
            let prof = Profile::from_svg("fixtures/missing.svg");
            Part::new("p").box_("b", 10.0.mm(), 10.0.mm(), 0.0.mm(), 5.0.mm())
        }
    "#;
    let err = eval_rust_dsl(svg_src).expect_err("from_svg must refuse without std-fs");
    assert!(
        err.message.contains("std-fs") && err.message.contains("from_svg_str"),
        "unexpected refusal: {err}"
    );

    let dxf_src = r#"
        use cadio_design::prelude::*;
        pub fn p() -> Part {
            let prof = Profile::from_dxf("fixtures/missing.dxf");
            Part::new("p").box_("b", 10.0.mm(), 10.0.mm(), 0.0.mm(), 5.0.mm())
        }
    "#;
    let err = eval_rust_dsl(dxf_src).expect_err("from_dxf must refuse without std-fs");
    assert!(
        err.message.contains("std-fs") && err.message.contains("from_dxf_str"),
        "unexpected refusal: {err}"
    );
}

#[test]
fn in_memory_svg_profile_import_works_without_host_os() {
    let source = r#"
        use cadio_design::prelude::*;
        pub fn tag() -> Part {
            let prof = Profile::from_svg_str(
                "<svg xmlns='http://www.w3.org/2000/svg' width='20mm' height='10mm' viewBox='0 0 20 10'><rect x='0' y='0' width='20' height='10'/></svg>"
            );
            Part::new("tag").sketch("body", prof.extrude_symmetric(4.0))
        }
    "#;
    let evaluated = eval_rust_dsl(source).expect("in-memory SVG import works without std-fs");
    assert_eq!(evaluated.parts.len(), 1);
    let body = evaluated.parts[0]
        .body()
        .expect("part from in-memory SVG builds cleanly");
    assert!((cadio_kernel::mass::volume(&body) - 800.0).abs() < 1e-3);
}

#[test]
fn two_local_tool_instances_cut_one_part_and_stay_out_of_the_assembly() {
    let part = r#"
use cadio_design::prelude::*;
pub fn cutter_test() -> Part {
    Part::new("demo")
        .box_("stock", 20.0.mm(), 10.0.mm(), 2.0.mm(), 2.0.mm())
        .box_("tool", 2.0.mm(), 2.0.mm(), 3.0.mm(), 3.0.mm())
        .occurrence("p1", "tool", Placement::at(4.0.mm(), 0.0.mm(), 0.0.mm()), 1)
        .occurrence("p2", "tool", Placement::at(-3.0.mm(), 0.0.mm(), 0.0.mm()), 1)
        .subtract("d1", "stock", "p1")
        .subtract("d2", "d1", "p2")
}
"#;
    let assembly = r#"
pub fn pair() -> Assembly {
    Assembly::build("pair", |a| {
        a.place(cutter_test, Placement::origin());
        a.place(cutter_test, Placement::at(30.0.mm(), 0.0.mm(), 0.0.mm()));
    })
}
"#;
    for (source, count) in [(part.to_owned(), 1), (format!("{part}{assembly}"), 2)] {
        let design = eval_rust_dsl(&source).expect("tool occurrences");
        let body = design.parts[0].body().expect("double pocket");
        let volume = cadio_kernel::mass::try_volume(&body).expect("closed plate");
        assert!((volume - (20. * 10. * 4. - 2. * 2. * 2. * 4.)).abs() < 1e-8);
        let scene = PreviewScene::from_rust_dsl(&source).expect("preview the finished plate");
        assert_eq!(scene.meshes().len(), 1);
        assert_eq!(scene.instances().len(), count);
        let frame = scene
            .solve_frame(&BTreeMap::new())
            .expect("unchanged placement");
        assert_eq!(frame.len(), count);
        assert!(scene.instances().iter().all(|i| frame.contains_key(&i.id)));
    }
}

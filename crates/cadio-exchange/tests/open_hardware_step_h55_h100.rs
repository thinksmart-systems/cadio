//! Wave 2 regression suite for the `H55`–`H100` real-world open-hardware STEP expansion
//! (`fixtures/exchange/open-hardware-step/`).
//!
//! Covers all six root-cause clusters closed while expanding the corpus from 54 to 100 models:
//! 1. Watertight tessellation closure on valid solids (`H57`, `H59`, `H61`, `H68`, `H79`, `H83`, `H100`).
//! 2. Missing STEP entity subset readers (`DEGENERATE_TOROIDAL_SURFACE` `H69`/`H72`,
//!    `REPRESENTATION_MAP`/`MAPPED_ITEM` `H71`, non-length `MASS_MEASURE_WITH_UNIT` `H84`).
//! 3. Exact `SURFACE_OF_REVOLUTION` Green's-theorem volume integrals & HLR (`H60`, `H90`).
//! 4. Siemens NX edge tolerances, spline interval bounds & triangle-inequality NURBS mass (`H55`, `H56`, `H64`).
//! 5. Stage-2 local edits on NURBS, Onshape, and `BREP_WITH_VOIDS` solids (`H67`, `H73`, `H83`).
//! 6. `BREP_WITH_VOIDS` `.T.` `ORIENTED_CLOSED_SHELL` void admission & normalization (`H70`).

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{
    StepError, StepExportAssembly, StepPartSpec, read_assembly_with_report_as,
    read_step_with_report_as, write_step, write_step_assembly,
};
use cadio_exchange::svg::svg_sheet;
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::hlr::orthographic_sheet;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate_faces};
use cadio_model::{Body, BodyKind, OccurrencePlacement, SolidBoundary, Unit};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn openhw_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/open-hardware-step")
}

struct TempStep(PathBuf);

impl TempStep {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cadio-openhw-w2-{tag}-{}-{seq}.step",
            std::process::id()
        ));
        Self(path)
    }
}

impl Drop for TempStep {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn read_bodies(path: &Path) -> Vec<(String, String, OccurrencePlacement, Body)> {
    match read_assembly_with_report_as(path, Unit::Millimetre) {
        Ok((asm, report)) => {
            assert!(
                report.diagnostic.closed,
                "{} must import closed",
                path.display()
            );
            asm.instances
                .into_iter()
                .map(|inst| (inst.product_id, inst.name, inst.placement, inst.body))
                .collect()
        }
        Err(StepError::NoAssembly) => {
            let (body, report) =
                read_step_with_report_as(path, Unit::Millimetre).expect("import single solid");
            assert!(
                report.diagnostic.closed,
                "{} must import closed",
                path.display()
            );
            vec![(
                "single".to_owned(),
                "part".to_owned(),
                OccurrencePlacement::default(),
                body,
            )]
        }
        Err(other) => panic!("unexpected import error for {}: {other}", path.display()),
    }
}

fn assert_shells_watertight(tag: &str, body: &Body) {
    let face_meshes = tessellate_faces(body, body.tolerance).expect("tessellate_faces succeeds");
    let mut offset = 0usize;
    for (si, shell) in body.shells.iter().enumerate() {
        let end = offset + shell.faces.len();
        let tris: Vec<_> = face_meshes[offset..end]
            .iter()
            .flat_map(|(_, t)| t.iter().copied())
            .collect();
        offset = end;
        assert!(!tris.is_empty(), "{tag} shell[{si}] must be non-empty");
        assert!(
            is_closed(&tris),
            "{tag} shell[{si}] must tessellate watertight"
        );
    }
}

fn verify_occt_if_available(step_path: &Path, expected_solids: usize, expected_vol: f64) {
    let Ok(reader) = std::env::var("CADIO_STEP_READER") else {
        return;
    };
    let output = Command::new(&reader)
        .arg(step_path)
        .arg("--measure-solids")
        .output()
        .expect("invoke CADIO_STEP_READER");
    assert!(
        output.status.success(),
        "OCCT readback failed for {}: {}",
        step_path.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let solid_lines: Vec<&str> = stdout.lines().filter(|l| l.starts_with("SOLID ")).collect();
    assert_eq!(
        solid_lines.len(),
        expected_solids,
        "OCCT solid count mismatch for {}",
        step_path.display()
    );
    let vol: f64 = solid_lines
        .iter()
        .map(|line| {
            line.split_whitespace()
                .nth(13)
                .expect("volume column")
                .parse::<f64>()
                .expect("parse volume")
        })
        .sum();
    let rel = (vol - expected_vol).abs() / expected_vol.abs().max(1e-9);
    assert!(
        rel <= 1e-2,
        "OCCT readback volume {vol} diverged from expected {expected_vol} (rel={rel:.2e})"
    );
}

fn check_fixture_roundtrip(
    tag: &str,
    file: &str,
    expected_solids: usize,
    expected_vol: f64,
    max_rel: f64,
) {
    let path = openhw_dir().join(file);
    let items = read_bodies(&path);
    let mut total_solids = 0usize;
    let mut total_vol = 0.0_f64;
    for (idx, (_, _, _, body)) in items.iter().enumerate() {
        assert_eq!(body.kind, BodyKind::Solid, "{tag}[{idx}] must be solid");
        validate(body).expect("raw validate must pass without healing");
        assert_shells_watertight(&format!("{tag}[{idx}]"), body);
        total_solids += body
            .shells
            .iter()
            .filter(|s| !matches!(s.boundary, Some(SolidBoundary::Void(_))))
            .count();
        total_vol += mass::try_volume(body).expect("try_volume succeeds");
    }
    assert_eq!(total_solids, expected_solids, "{tag} solid count mismatch");
    let rel = (total_vol - expected_vol).abs() / expected_vol.abs().max(1e-9);
    assert!(
        rel <= max_rel,
        "{tag} volume {total_vol} vs expected {expected_vol} (rel={rel:.2e})"
    );
    let out = TempStep::new(tag);
    if items.len() == 1 {
        write_step(&out.0, &items[0].3, Unit::Millimetre).expect("re-export single STEP");
    } else {
        let mut grouped: BTreeMap<String, (String, Body, Vec<OccurrencePlacement>)> =
            BTreeMap::new();
        for (pid, name, placement, body) in items {
            grouped
                .entry(pid)
                .and_modify(|e| e.2.push(placement))
                .or_insert_with(|| (name, body, vec![placement]));
        }
        let asm = StepExportAssembly {
            name: format!("{tag}_reexport"),
            unit: Unit::Millimetre,
            parts: grouped
                .into_values()
                .map(|(name, body, placements)| StepPartSpec {
                    name,
                    body,
                    color_rgb: None,
                    placements,
                })
                .collect(),
        };
        write_step_assembly(&out.0, &asm).expect("re-export assembly STEP");
    }
    verify_occt_if_available(&out.0, expected_solids, expected_vol);
}

fn check_fixture_cadio_and_occt_roundtrip(
    tag: &str,
    file: &str,
    expected_solids: usize,
    expected_vol: f64,
    max_rel: f64,
    expect_degenerate_torus_entity: bool,
) {
    let path = openhw_dir().join(file);
    let items = read_bodies(&path);
    let out = TempStep::new(&format!("{tag}_rt"));
    if items.len() == 1 {
        write_step(&out.0, &items[0].3, Unit::Millimetre).expect("re-export single STEP");
    } else {
        let mut grouped: BTreeMap<String, (String, Body, Vec<OccurrencePlacement>)> =
            BTreeMap::new();
        for (pid, name, placement, body) in items {
            grouped
                .entry(pid)
                .and_modify(|e| e.2.push(placement))
                .or_insert_with(|| (name, body, vec![placement]));
        }
        let asm = StepExportAssembly {
            name: format!("{tag}_reexport"),
            unit: Unit::Millimetre,
            parts: grouped
                .into_values()
                .map(|(name, body, placements)| StepPartSpec {
                    name,
                    body,
                    color_rgb: None,
                    placements,
                })
                .collect(),
        };
        write_step_assembly(&out.0, &asm).expect("re-export assembly STEP");
    }
    let exported_text = fs::read_to_string(&out.0).expect("read exported STEP text");
    assert_eq!(
        exported_text.contains("DEGENERATE_TOROIDAL_SURFACE"),
        expect_degenerate_torus_entity,
        "{tag} exported STEP DEGENERATE_TOROIDAL_SURFACE presence mismatch"
    );
    let roundtripped = read_bodies(&out.0);
    let mut rt_solids = 0usize;
    let mut rt_vol = 0.0_f64;
    for (idx, (_, _, _, body)) in roundtripped.iter().enumerate() {
        assert_eq!(
            body.kind,
            BodyKind::Solid,
            "{tag} roundtrip[{idx}] must be solid"
        );
        validate(body).expect("roundtrip STEP must validate without healing");
        rt_solids += body
            .shells
            .iter()
            .filter(|s| !matches!(s.boundary, Some(SolidBoundary::Void(_))))
            .count();
        rt_vol += mass::try_volume(body).expect("roundtrip try_volume succeeds");
    }
    assert_eq!(
        rt_solids, expected_solids,
        "{tag} roundtrip solid count mismatch"
    );
    let rt_rel = (rt_vol - expected_vol).abs() / expected_vol.abs().max(1e-9);
    assert!(
        rt_rel <= max_rel,
        "{tag} roundtrip volume {rt_vol} vs expected {expected_vol} (rel={rt_rel:.2e})"
    );
    verify_occt_if_available(&out.0, expected_solids, expected_vol);
}

#[test]
fn h55_h100_cluster1_watertight_closure_on_valid_solids() {
    // NX11 multi-solid header (H57), CATIA extrusion/B-spline housings (H59, H61),
    // Rhino INCH B-spline duct (H68), SolidWorks lemon-torus mold (H79), and CM labeler (H100).
    for (tag, file, solids, vol, max_rel) in [
        ("H57", "57_mriya_header_nx11_asm.step", 8, 79.816_461, 1e-4),
        (
            "H59",
            "59_lass4u_sensor_box_catia.step",
            1,
            28_034.965_935,
            1e-4,
        ),
        (
            "H61",
            "61_rtvc_rocket_gimbal_catia.step",
            1,
            449.719_404,
            1e-3,
        ),
        (
            "H68",
            "68_cnc_dust_inlet_rhino_in.step",
            1,
            145_128.580_831,
            1e-4,
        ),
        (
            "H79",
            "79_tracepaw_tactile_mold_sw2021.step",
            1,
            102_101.825_017,
            1e-4,
        ),
        (
            "H100",
            "100_etkt_labeler_housing_cm.step",
            1,
            90_852_433.821_535,
            1e-4,
        ),
    ] {
        check_fixture_roundtrip(tag, file, solids, vol, max_rel);
    }
}

#[test]
fn h55_h100_cluster2_step_entity_readers_and_degenerate_torus_roundtrip() {
    // DEGENERATE_TOROIDAL_SURFACE (.T./.F.) on Shapr3D (H69) & Onshape M/AP242 (H72),
    // REPRESENTATION_MAP / MAPPED_ITEM on zoo.dev AP242 (H71), and non-length
    // MASS_MEASURE_WITH_UNIT / CONVERSION_BASED_UNIT + BREP_WITH_VOIDS on Fusion AP242 (H84).
    for (tag, file, solids, vol, max_rel, expect_degen) in [
        (
            "H69",
            "69_hkcam_enclosure_shapr3d_asm.step",
            3,
            21_727.679_487,
            1e-4,
            true,
        ),
        (
            "H71",
            "71_echopilot_drone_case_zoo.step",
            1,
            17_264.995_835,
            1e-4,
            false,
        ),
        (
            "H72",
            "72_blackpants_backpanel_onshape_m.step",
            1,
            27_674.276_111,
            1e-4,
            true,
        ),
        (
            "H79",
            "79_tracepaw_tactile_mold_sw2021.step",
            1,
            102_101.825_017,
            1e-4,
            false,
        ),
        (
            "H84",
            "84_elrobot_base_shield_atf_ap242_voids.step",
            1,
            4_403.501_436,
            1e-4,
            false,
        ),
    ] {
        check_fixture_roundtrip(tag, file, solids, vol, max_rel);
        check_fixture_cadio_and_occt_roundtrip(tag, file, solids, vol, max_rel, expect_degen);
    }

    // Geometry-bearing `MAPPED_ITEM` / `REPRESENTATION_MAP` inside an actual `SHAPE_REPRESENTATION`
    // must be explicitly refused rather than silently dropping placements or duplicate instances.
    let mapped_shape_step = TempStep::new("refuse_mapped_shape");
    fs::write(
        &mapped_shape_step.0,
        "ISO-10303-21;\n\
         HEADER;\n\
         FILE_DESCRIPTION(('mapped shape'),'2;1');\n\
         FILE_NAME('mapped.step','2026-01-01T00:00:00',(''),(''),'','','');\n\
         FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));\n\
         ENDSEC;\n\
         DATA;\n\
         #1 = CARTESIAN_POINT('', (0., 0., 0.));\n\
         #2 = CARTESIAN_POINT('', (25., 0., 0.));\n\
         #3 = DIRECTION('', (0., 0., 1.));\n\
         #4 = DIRECTION('', (1., 0., 0.));\n\
         #5 = AXIS2_PLACEMENT_3D('', #1, #3, #4);\n\
         #6 = AXIS2_PLACEMENT_3D('', #2, #3, #4);\n\
         #7 = (LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI., .METRE.));\n\
         #8 = (GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNIT_ASSIGNED_CONTEXT((#7)) REPRESENTATION_CONTEXT('', '3D'));\n\
         #9 = ADVANCED_BREP_SHAPE_REPRESENTATION('', (), #8);\n\
         #10 = REPRESENTATION_MAP(#5, #9);\n\
         #11 = MAPPED_ITEM('', #10, #6);\n\
         #12 = SHAPE_REPRESENTATION('', (#11), #8);\n\
         ENDSEC;\n\
         END-ISO-10303-21;\n",
    )
    .expect("write synthetic mapped shape STEP");
    let err = read_step_with_report_as(&mapped_shape_step.0, Unit::Millimetre)
        .expect_err("geometry-bearing MAPPED_ITEM in SHAPE_REPRESENTATION must be refused");
    assert!(
        matches!(err, StepError::Unknown { ref entity } if entity == "MAPPED_ITEM" || entity == "REPRESENTATION_MAP")
            || matches!(err, StepError::Unsupported(_)),
        "expected explicit Unknown/Unsupported refusal for geometry-bearing MAPPED_ITEM, got {err:?}"
    );
}

#[test]
fn h55_h100_cluster3_revolution_exact_volume_and_fast_hlr() {
    // CATIA SURFACE_OF_REVOLUTION fingertip (H60) and FreeCAD BREP_WITH_VOIDS + Revolution (H90).
    check_fixture_roundtrip(
        "H60",
        "60_piezo_haptic_fingertip_catia.step",
        1,
        726.019_601,
        1e-4,
    );
    check_fixture_roundtrip(
        "H90",
        "90_particle_detector_bpx61_freecad_voids.step",
        1,
        113.866_259,
        1e-4,
    );

    // Verify Revolution silhouettes project cleanly in 4-view orthographic HLR + SVG.
    let items = read_bodies(&openhw_dir().join("60_piezo_haptic_fingertip_catia.step"));
    let body = &items[0].3;
    let sheet = orthographic_sheet(&[("h60", body)], body.tolerance);
    assert!(!sheet.front.is_empty() && !sheet.top.is_empty() && !sheet.right.is_empty());
    let svg = svg_sheet(&sheet, "H60", Unit::Millimetre);
    assert!(svg.contains("<svg") && svg.contains("<path"));
}

#[test]
fn h55_h100_cluster4_nx_tolerances_splines_and_triangle_inequality_nurbs_mass() {
    // Siemens NX9 multi-solid edge tolerances (H55), NX2206 spline intervals & mixed-length
    // NURBS face per-edge tolerances (H56), and Inventor herringbone gear triangle-inequality
    // vertex-to-surface projection in NURBS mass integration (H64).
    check_fixture_roundtrip(
        "H55",
        "55_openbot_rear_compartment_nx.step",
        10,
        608_975.832_562,
        1e-4,
    );
    check_fixture_roundtrip(
        "H56",
        "56_oomwoo_cliff_bumper_nx2206.step",
        3,
        4_150.402_697,
        1e-4,
    );
    check_fixture_roundtrip(
        "H64",
        "64_pantilt_herringbone_gear_inv.step",
        1,
        3_411.078_277,
        1e-4,
    );
}

#[test]
fn h55_h100_cluster5_and_cluster6_voids_and_stage2_local_edits() {
    // Cluster 6: HOOPS Exchange BREP_WITH_VOIDS with .T. ORIENTED_CLOSED_SHELL (H70).
    check_fixture_roundtrip(
        "H70",
        "70_levels54_kbd_case_hoops_voids.step",
        1,
        62_729.226_695,
        1e-4,
    );

    // Cluster 5: Stage-2 local fillet on Stage-1 passing Rhino NURBS (H67), Onshape M/AP242
    // (H73), and Fusion BREP_WITH_VOIDS eyepiece with partial arc clearance (H83).
    for (tag, file, radius) in [
        ("H67", "67_rhinopad_macropad_case_rhino.step", 0.2),
        ("H73", "73_leader_arm_base_onshape_m.step", 0.15),
        ("H83", "83_mousegoggles_eyepiece_atf_voids.step", 0.15),
    ] {
        let items = read_bodies(&openhw_dir().join(file));
        let body = &items[0].3;
        validate(body).expect("base body validates");
        assert_shells_watertight(tag, body);
        let edited = body
            .edges
            .iter()
            .find_map(|edge| {
                let candidate = fillet_edges(body, &[edge.id], radius, body.tolerance)
                    .ok()?
                    .body;
                validate(&candidate).ok()?;
                let tris = tessellate_faces(&candidate, candidate.tolerance).ok()?;
                let all_tris: Vec<_> = tris.into_iter().flat_map(|(_, t)| t).collect();
                is_closed(&all_tris).then_some(candidate)
            })
            .unwrap_or_else(|| panic!("{tag}: expected at least one watertight fillet edit"));
        let orig_vol = mass::try_volume(body).expect("orig volume");
        let new_vol = mass::try_volume(&edited).expect("edited volume");
        assert!(
            (new_vol - orig_vol).abs() > 1e-6,
            "{tag}: local fillet must change enclosed volume ({orig_vol} -> {new_vol})"
        );
    }
}

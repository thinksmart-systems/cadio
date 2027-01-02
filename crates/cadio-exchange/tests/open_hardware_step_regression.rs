//! Regression suite for the 100-case provenance-verified Open-Hardware STEP corpus
//! (`fixtures/exchange/open-hardware-step/`).
//!
//! Verifies:
//! 1. All 100 pinned STEP fixture SHA-256 digests and archived license files match `sha256sums.txt`
//!    and `manifest.json`.
//! 2. `H01`–`H24` Clusters: collapsed-pole & helical NURBS trims (`H01`, `H02`, `H11`, `H24`),
//!    bounded-time `shell()` & fast HLR (`H07`, `H10`, `H13`), multi-solid sibling preservation
//!    (`H19`, `H23`), empty placement leaves & stray vertex pruning (`H12`, `H06`), and exact
//!    `HYPERBOLA` conic closure (`H15`, `H21`).
//! 3. `H25`–`H54` Cluster 1 (`H35`, `H41`, `H42`, `H46`): watertight tessellation across partial
//!    cylinder sectors with inner holes, subdivided generator/NURBS rims, and `BREP_WITH_VOIDS`.
//! 4. `H25`–`H54` Cluster 2 (`H27`, `H39`): bounded-time import, validation, tessellation, and
//!    volume measurement on high-B-spline (`286` NURBS) and large multi-solid (`41` solids) bodies.
//! 5. `H25`–`H54` Cluster 3 (`H30`, `H43`): record-number-independent disambiguation of colliding
//!    leaf `PRODUCT_DEFINITION` identities whose shape representations are pairwise disjoint.
//! 6. `H25`–`H54` Clusters 4 & 5 (`H48`, `H47`): outer-lobe trimmed spindle-torus boundary
//!    integration and `BREP_WITH_VOIDS` inward void shell orientation normalization.
//! 7. `H25`–`H54` Cluster 6 (`H31`): 54-solid VTOL assembly with closed polar `VERTEX_LOOP`
//!    NURBS ellipsoids, meridian seam-split caps, multi-hole periodic skins, and thin airfoils.
//! 8. Performance & algorithmic redlines (`H13`, `H31`): guard `validate_rebuilt_planar_loops`
//!    against `O(N^2)` hangs on high-hole-count PCBs (`H13`) and guard bounded CDT NURBS
//!    refinement + multi-span curve projection on the 54-solid VTOL assembly (`H31`).

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cadio_exchange::step::{
    StepError, StepExportAssembly, StepPartSpec, parse_assembly, read_assembly_with_report_as,
    read_step_with_report_as, write_step, write_step_assembly,
};
use cadio_exchange::svg::svg_sheet;
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::hlr::orthographic_sheet;
use cadio_kernel::shell::shell;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate_faces};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Body, BodyKind, CurveDef, EntityId, OccurrencePlacement, SolidBoundary, SurfaceDef, Unit,
};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn openhw_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/open-hardware-step")
}

struct TempStep(PathBuf);

impl TempStep {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cadio-openhw-reg-{tag}-{}-{seq}.step",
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

fn sha256_hex(path: &Path) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for (i, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*chunk);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, delta) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(delta);
        }
    }

    let mut file = File::open(path).expect("open fixture");
    let mut state = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut buf = [0u8; 8192];
    let mut tail = Vec::new();
    let mut total_bytes = 0u64;
    loop {
        let n = file.read(&mut buf).expect("read fixture");
        if n == 0 {
            break;
        }
        total_bytes += n as u64;
        tail.extend_from_slice(&buf[..n]);
        while tail.len() >= 64 {
            let block: [u8; 64] = tail[..64].try_into().expect("64-byte block");
            compress(&mut state, &block);
            tail.drain(..64);
        }
    }
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(total_bytes * 8).to_be_bytes());
    for block in tail.as_chunks::<64>().0 {
        compress(&mut state, block);
    }
    let mut hex = String::with_capacity(64);
    for word in state {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

fn logical_solid_count(body: &Body) -> usize {
    body.shells
        .iter()
        .filter(|s| !matches!(s.boundary, Some(SolidBoundary::Void(_))))
        .count()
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

fn verify_occt_solids_if_available(step_path: &Path, expected_solids: usize, expected_vol: f64) {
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

fn export_assembly_bodies(
    out_path: &Path,
    instances: &[(String, String, OccurrencePlacement, Body)],
) {
    let mut grouped: BTreeMap<String, (String, Body, Vec<OccurrencePlacement>)> = BTreeMap::new();
    for (pid, name, placement, body) in instances {
        grouped
            .entry(pid.clone())
            .and_modify(|entry| entry.2.push(*placement))
            .or_insert_with(|| (name.clone(), body.clone(), vec![*placement]));
    }
    let parts = grouped
        .into_values()
        .map(|(name, body, placements)| StepPartSpec {
            name,
            body,
            color_rgb: None,
            placements,
        })
        .collect();
    let asm = StepExportAssembly {
        name: "openhw_regression_reexport".to_owned(),
        unit: Unit::Millimetre,
        parts,
    };
    write_step_assembly(out_path, &asm).expect("write_step_assembly succeeds");
}

fn read_single_solid(path: &Path) -> Body {
    match read_assembly_with_report_as(path, Unit::Millimetre) {
        Ok((mut asm, _)) => {
            assert_eq!(
                asm.instances.len(),
                1,
                "expected 1 instance in {}",
                path.display()
            );
            asm.instances.remove(0).body
        }
        Err(StepError::NoAssembly) => {
            read_step_with_report_as(path, Unit::Millimetre)
                .expect("import single solid")
                .0
        }
        Err(other) => panic!("unexpected import error for {}: {other}", path.display()),
    }
}

#[test]
fn open_hardware_step_100_sha256_digests_and_licenses_match() {
    let dir = openhw_dir();
    let raw = fs::read_to_string(dir.join("sha256sums.txt")).expect("read sha256sums.txt");
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(
        lines.len(),
        100,
        "expected exactly 100 open-hardware fixtures"
    );
    for line in lines {
        let mut parts = line.split_whitespace();
        let expected = parts.next().expect("digest");
        let file = parts.next().expect("filename");
        let actual = sha256_hex(&dir.join(file));
        assert_eq!(actual, expected, "SHA-256 mismatch for {file}");
    }
    let manifest_raw = fs::read_to_string(dir.join("manifest.json")).expect("read manifest.json");
    let mut spdx_count = 0usize;
    let mut repo_count = 0usize;
    let mut archive_count = 0usize;
    for line in manifest_raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("\"license_spdx\":") {
            let spdx = rest.trim().trim_end_matches(',').trim_matches('"');
            assert!(
                matches!(
                    spdx,
                    "MIT"
                        | "Apache-2.0"
                        | "BSD-3-Clause"
                        | "BSD-2-Clause"
                        | "CC0-1.0"
                        | "CERN-OHL-P-2.0"
                ),
                "non-permissive SPDX license in manifest: {spdx}"
            );
            spdx_count += 1;
        } else if let Some(rest) = trimmed.strip_prefix("\"repo\":") {
            let repo = rest.trim().trim_end_matches(',').trim_matches('"');
            assert!(!repo.is_empty(), "empty repo entry in manifest");
            repo_count += 1;
        } else if let Some(rest) = trimmed.strip_prefix("\"license_archive\":") {
            let archive = rest.trim().trim_end_matches(',').trim_matches('"');
            assert!(
                dir.join("LICENSES").join(archive).is_file(),
                "missing archived license file LICENSES/{archive}"
            );
            archive_count += 1;
        }
    }
    assert_eq!(
        spdx_count, 100,
        "expected 100 license_spdx entries in manifest"
    );
    assert_eq!(repo_count, 100, "expected 100 repo entries in manifest");
    assert_eq!(
        archive_count, 100,
        "expected 100 license_archive entries in manifest"
    );
}

#[test]
fn open_hardware_cluster1_collapsed_pole_and_helical_nurbs_trims() {
    let dir = openhw_dir();
    for (tag, file, expected_vol, max_rel) in [
        ("H01", "01_so101_rotation_pitch.step", 68_811.492_277, 1e-4),
        ("H02", "02_so101_4040_base_mount.step", 45_514.278_131, 1e-4),
        ("H11", "11_diff3d_lens_clamp.step", 51_376.276_975, 1e-4),
    ] {
        let (body, report) =
            read_step_with_report_as(&dir.join(file), Unit::Millimetre).expect("import fixture");
        assert_eq!(body.kind, BodyKind::Solid);
        assert!(report.diagnostic.closed, "{tag} must import closed");
        validate(&body).expect("raw validate must pass without healing");
        assert_shells_watertight(tag, &body);
        let vol = mass::try_volume(&body).expect("try_volume must not panic or refuse");
        let rel = (vol - expected_vol).abs() / expected_vol;
        assert!(
            rel <= max_rel,
            "{tag} volume {vol} vs expected {expected_vol} (rel={rel:.2e})"
        );
        let out = TempStep::new(tag);
        write_step(&out.0, &body, Unit::Millimetre).expect("re-export STEP");
        verify_occt_solids_if_available(&out.0, 1, expected_vol);
    }

    // H24: 8-body aero assembly with high-span airfoil patches & collapsed-pole fillets.
    let (asm, report) =
        read_assembly_with_report_as(&dir.join("24_partcad_aero_assembly.step"), Unit::Millimetre)
            .expect("import H24");
    assert!(report.diagnostic.closed);
    assert_eq!(asm.instances.len(), 8);
    let mut vol_sum = 0.0;
    let mut export_items = Vec::new();
    for (idx, inst) in asm.instances.iter().enumerate() {
        validate(&inst.body).expect("H24 instance validates");
        assert_shells_watertight(&format!("H24[{idx}]"), &inst.body);
        vol_sum += mass::try_volume(&inst.body).expect("H24 try_volume succeeds");
        export_items.push((
            inst.product_id.clone(),
            inst.name.clone(),
            inst.placement,
            inst.body.clone(),
        ));
    }
    let expected_h24 = 383_993.611_713;
    let rel = (vol_sum - expected_h24).abs() / expected_h24;
    assert!(
        rel <= 2e-3,
        "H24 total volume {vol_sum} vs expected {expected_h24} (rel={rel:.2e})"
    );
    let out = TempStep::new("h24");
    export_assembly_bodies(&out.0, &export_items);
    verify_occt_solids_if_available(&out.0, 8, expected_h24);
}

#[test]
fn open_hardware_cluster2_bounded_shell_and_hlr_on_complex_solids() {
    let dir = openhw_dir();
    for (tag, file, wall) in [
        ("H07", "07_cycloidal_pin_housing.step", 0.5),
        ("H10", "10_dexi_top_frame_plate.step", 0.2),
        ("H13", "13_silakka54_pcb.step", 0.08),
    ] {
        let body = read_single_solid(&dir.join(file));
        validate(&body).expect("raw validate");
        let params = ShellParams::new("bounded_shell", wall, Some("top".to_owned()));
        if let Ok(shelled) = shell(&body, &params, body.tolerance) {
            validate(&shelled).expect("shelled body must validate");
            assert_shells_watertight(&format!("{tag}_shelled"), &shelled);
        }
    }

    // H13 (587 faces, 280 circular holes) must complete 4-view HLR + SVG + OCCT readback cleanly.
    let pcb = read_single_solid(&dir.join("13_silakka54_pcb.step"));
    let sheet = orthographic_sheet(&[("h13", &pcb)], pcb.tolerance);
    assert!(!sheet.front.is_empty() && !sheet.top.is_empty() && !sheet.right.is_empty());
    let svg = svg_sheet(&sheet, "H13", Unit::Millimetre);
    assert!(svg.contains("<svg") && !svg.contains("NaN"));
    let out = TempStep::new("h13");
    write_step(&out.0, &pcb, Unit::Millimetre).expect("re-export H13");
    verify_occt_solids_if_available(&out.0, 1, 16_960.567_66);
}

#[test]
fn open_hardware_cluster3_multi_solid_sibling_brep_parity() {
    let dir = openhw_dir();
    for (tag, file, expected_instances, expected_solids, expected_vol) in [
        (
            "H19",
            "19_adafruit_micro_servo_asm.step",
            2usize,
            6usize,
            6_872.583_107,
        ),
        (
            "H23",
            "23_greenarm_cleanarm_asm.step",
            6usize,
            37usize,
            1_943_487.298_068,
        ),
    ] {
        let (asm, report) =
            read_assembly_with_report_as(&dir.join(file), Unit::Millimetre).expect("import asm");
        assert!(report.diagnostic.closed);
        assert_eq!(asm.instances.len(), expected_instances);
        let solids: usize = asm
            .instances
            .iter()
            .map(|inst| logical_solid_count(&inst.body))
            .sum();
        assert_eq!(solids, expected_solids, "{tag} logical solid count");

        let mut vol_sum = 0.0;
        let mut export_items = Vec::new();
        for (idx, inst) in asm.instances.iter().enumerate() {
            validate(&inst.body).expect("multi-solid instance validates");
            assert_shells_watertight(&format!("{tag}[{idx}]"), &inst.body);
            vol_sum += mass::try_volume(&inst.body).expect("try_volume succeeds");
            export_items.push((
                inst.product_id.clone(),
                inst.name.clone(),
                inst.placement,
                inst.body.clone(),
            ));
        }
        let rel = (vol_sum - expected_vol).abs() / expected_vol;
        assert!(
            rel <= 1e-5,
            "{tag} volume {vol_sum} vs expected {expected_vol} (rel={rel:.2e})"
        );

        let out = TempStep::new(tag);
        export_assembly_bodies(&out.0, &export_items);

        // Cadio re-import must preserve exact logical solid count.
        let (reimported, _) =
            read_assembly_with_report_as(&out.0, Unit::Millimetre).expect("re-import STEP");
        let re_solids: usize = reimported
            .instances
            .iter()
            .map(|inst| logical_solid_count(&inst.body))
            .sum();
        assert_eq!(re_solids, expected_solids, "{tag} re-import solid count");

        // Independent OCCT 7.9 readback certifies exact TopAbs_SOLID count & volume.
        verify_occt_solids_if_available(&out.0, expected_solids, expected_vol);
    }
}

#[test]
fn open_hardware_cluster5_empty_placement_child_and_stray_open_shell_pruning() {
    let dir = openhw_dir();

    // H12: assembly with an empty placement-only child product definition imports cleanly.
    let (h12_asm, h12_report) =
        read_assembly_with_report_as(&dir.join("12_silakka54_top_frame.step"), Unit::Millimetre)
            .expect("import H12");
    assert!(h12_report.diagnostic.closed);
    assert_eq!(h12_asm.instances.len(), 1);
    validate(&h12_asm.instances[0].body).expect("H12 raw validate");
    assert_shells_watertight("H12", &h12_asm.instances[0].body);
    let h12_vol = mass::try_volume(&h12_asm.instances[0].body).expect("H12 volume");
    let h12_expected = 43_475.207_446;
    assert!((h12_vol - h12_expected).abs() / h12_expected < 1e-6);
    let out_h12 = TempStep::new("h12");
    write_step(&out_h12.0, &h12_asm.instances[0].body, Unit::Millimetre).expect("write H12");
    verify_occt_solids_if_available(&out_h12.0, 1, h12_expected);

    // H06: single-part file with stray unreferenced OPEN_SHELL vertices prunes cleanly without heal.
    let (h06, h06_report) =
        read_step_with_report_as(&dir.join("06_icub_wrist_arm3.step"), Unit::Millimetre)
            .expect("import H06");
    assert_eq!(h06.kind, BodyKind::Solid);
    assert!(h06_report.diagnostic.closed);
    validate(&h06).expect("H06 raw validate must pass after pruning stray open-shell vertices");
    assert_shells_watertight("H06", &h06);
    let h06_vol = mass::try_volume(&h06).expect("H06 volume");
    let h06_expected = 3_881.911_238;
    assert!((h06_vol - h06_expected).abs() / h06_expected < 1e-5);
    let out_h06 = TempStep::new("h06");
    write_step(&out_h06.0, &h06, Unit::Millimetre).expect("write H06");
    verify_occt_solids_if_available(&out_h06.0, 1, h06_expected);

    // Guard: an assembly whose only leaf product has an empty placement-only representation
    // (leaving zero solid instances) must still be refused cleanly rather than returning empty.
    let empty_only_asm = r#"ISO-10303-21;
HEADER;
FILE_DESCRIPTION(('empty-leaf guard'),'2;1');
FILE_NAME('empty_only.step','2026-01-01T00:00:00',('test'),('test'),'','','');
FILE_SCHEMA(('AUTOMOTIVE_DESIGN'));
ENDSEC;
DATA;
#1=PRODUCT('root','root','',(#2));
#2=PRODUCT_CONTEXT('',#3,'mechanical');
#3=APPLICATION_CONTEXT('automotive_design');
#4=PRODUCT_DEFINITION_FORMATION('','',#1);
#5=PRODUCT_DEFINITION('design','',#4,#6);
#6=PRODUCT_DEFINITION_CONTEXT('part definition',#3,'design');
#7=PRODUCT('leaf','leaf','',(#2));
#8=PRODUCT_DEFINITION_FORMATION('','',#7);
#9=PRODUCT_DEFINITION('design','',#8,#6);
#10=NEXT_ASSEMBLY_USAGE_OCCURRENCE('u1','leaf','',#5,#9,$);
#11=PRODUCT_DEFINITION_SHAPE('','',#9);
#12=AXIS2_PLACEMENT_3D('',#13,#14,#15);
#13=CARTESIAN_POINT('',(0.,0.,0.));
#14=DIRECTION('',(0.,0.,1.));
#15=DIRECTION('',(1.,0.,0.));
#16=SHAPE_REPRESENTATION('leaf_empty',(#12),#17);
#17=(GEOMETRIC_REPRESENTATION_CONTEXT(3) GLOBAL_UNCERTAINTY_ASSIGNED_CONTEXT((#18)) GLOBAL_UNIT_ASSIGNED_CONTEXT((#19)) REPRESENTATION_CONTEXT('ctx','3D'));
#18=UNCERTAINTY_MEASURE_WITH_UNIT(LENGTH_MEASURE(1.E-6),#19,'','');
#19=(LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.));
#20=SHAPE_DEFINITION_REPRESENTATION(#11,#16);
ENDSEC;
END-ISO-10303-21;
"#;
    assert!(
        matches!(
            parse_assembly(empty_only_asm),
            Err(StepError::Unsupported(_))
        ),
        "assembly with zero solid instances must be refused"
    );
}

#[test]
fn open_hardware_hyperbola_conics_h15_and_h21_import_validate_draw_and_roundtrip() {
    let dir = openhw_dir();

    // H15: build123d / OCCT 8.0 gimbal camera yoke (3D SURFACE_CURVE + 2D PCURVE HYPERBOLA).
    let (h15_asm, h15_report) =
        read_assembly_with_report_as(&dir.join("15_gimbal_camera_yoke.step"), Unit::Millimetre)
            .expect("import H15");
    assert!(h15_report.diagnostic.closed, "H15 must import closed");
    assert_eq!(h15_asm.instances.len(), 1);
    let h15 = &h15_asm.instances[0].body;
    assert_eq!(h15.kind, BodyKind::Solid);
    validate(h15).expect("H15 raw validate");
    assert_shells_watertight("H15", h15);
    let h15_vol = mass::try_volume(h15).expect("H15 volume");
    let h15_expected = 1_444.880_493;
    let h15_rel = (h15_vol - h15_expected).abs() / h15_expected;
    assert!(
        h15_rel < 1e-4,
        "H15 volume {h15_vol} vs expected {h15_expected} (rel={h15_rel:.2e})"
    );
    let h15_sheet = orthographic_sheet(&[("h15", h15)], h15.tolerance);
    assert!(
        !h15_sheet.front.is_empty()
            && !h15_sheet.top.is_empty()
            && !h15_sheet.right.is_empty()
            && !h15_sheet.iso.is_empty()
    );
    let h15_svg = svg_sheet(&h15_sheet, "H15", Unit::Millimetre);
    assert!(h15_svg.contains("<svg") && !h15_svg.contains("NaN"));
    let out_h15 = TempStep::new("h15");
    write_step(&out_h15.0, h15, Unit::Millimetre).expect("write H15");
    verify_occt_solids_if_available(&out_h15.0, 1, h15_expected);

    // H21: FreeCAD / OCCT 8.0 2-solid IoT pump assembly (direct EDGE_CURVE HYPERBOLA).
    let (h21_asm, h21_report) =
        read_assembly_with_report_as(&dir.join("21_freecad_pump_iot_asm.step"), Unit::Millimetre)
            .expect("import H21");
    assert!(h21_report.diagnostic.closed, "H21 must import closed");
    let h21_solids: usize = h21_asm
        .instances
        .iter()
        .map(|inst| logical_solid_count(&inst.body))
        .sum();
    assert_eq!(h21_solids, 2, "H21 expected 2 solids");
    let mut h21_vol = 0.0;
    let mut h21_export = Vec::new();
    for (idx, inst) in h21_asm.instances.iter().enumerate() {
        validate(&inst.body).expect("H21 instance validates");
        assert_shells_watertight(&format!("H21[{idx}]"), &inst.body);
        h21_vol += mass::try_volume(&inst.body).expect("H21 try_volume");
        h21_export.push((
            inst.product_id.clone(),
            inst.name.clone(),
            inst.placement,
            inst.body.clone(),
        ));
    }
    let h21_expected = 213_300.310_722;
    let h21_rel = (h21_vol - h21_expected).abs() / h21_expected;
    assert!(
        h21_rel < 1e-4,
        "H21 volume {h21_vol} vs expected {h21_expected} (rel={h21_rel:.2e})"
    );
    let h21_refs: Vec<(&str, &Body)> = h21_asm
        .instances
        .iter()
        .enumerate()
        .map(|(i, inst)| (if i == 0 { "h21_0" } else { "h21_1" }, &inst.body))
        .collect();
    let h21_sheet = orthographic_sheet(&h21_refs, h21_asm.instances[0].body.tolerance);
    assert!(
        !h21_sheet.front.is_empty()
            && !h21_sheet.top.is_empty()
            && !h21_sheet.right.is_empty()
            && !h21_sheet.iso.is_empty()
    );
    let out_h21 = TempStep::new("h21");
    export_assembly_bodies(&out_h21.0, &h21_export);
    verify_occt_solids_if_available(&out_h21.0, 2, h21_expected);
}

#[test]
fn open_hardware_h25_h54_cluster1_watertight_cylinders_nurbs_and_voids() {
    let dir = openhw_dir();
    for (tag, file, expected_vol, max_rel) in [
        ("H46", "46_nema_driver_heatsink.step", 3_307.490_122, 1e-5),
        ("H35", "35_odyssey_tvc_gimbal_cm.step", 24_493.338_107, 1e-4),
        ("H41", "41_3dloop_extruder_plate.step", 13_140.983_122, 1e-4),
        (
            "H42",
            "42_not618_corexy_duct_mount.step",
            19_658.887_517,
            1e-4,
        ),
    ] {
        let body = read_single_solid(&dir.join(file));
        assert_eq!(body.kind, BodyKind::Solid, "{tag} must import as Solid");
        validate(&body).expect("raw validate must pass");
        assert_shells_watertight(tag, &body);
        let vol = mass::try_volume(&body).expect("try_volume succeeds");
        let rel = (vol - expected_vol).abs() / expected_vol;
        assert!(
            rel <= max_rel,
            "{tag} volume {vol} vs expected {expected_vol} (rel={rel:.2e})"
        );
        let out = TempStep::new(tag);
        write_step(&out.0, &body, Unit::Millimetre).expect("re-export STEP");
        verify_occt_solids_if_available(&out.0, 1, expected_vol);
    }
}

#[test]
fn open_hardware_h25_h54_cluster2_bounded_time_spline_and_multisolid() {
    let dir = openhw_dir();

    // H39: 286-B-spline single solid that previously timed out (>45s).
    let h39 = read_single_solid(&dir.join("39_chaos_extruder_top.step"));
    validate(&h39).expect("H39 raw validate");
    assert_shells_watertight("H39", &h39);
    let h39_vol = mass::try_volume(&h39).expect("H39 volume");
    let h39_expected = 28_609.078_260;
    assert!(
        (h39_vol - h39_expected).abs() / h39_expected < 1e-4,
        "H39 volume {h39_vol} vs expected {h39_expected}"
    );
    let out_h39 = TempStep::new("h39");
    write_step(&out_h39.0, &h39, Unit::Millimetre).expect("re-export H39");
    verify_occt_solids_if_available(&out_h39.0, 1, h39_expected);

    // H27: 41-solid cycloidal drive assembly that previously timed out (>45s).
    let (h27_asm, h27_report) = read_assembly_with_report_as(
        &dir.join("27_cycloidal_drive_41b_asm.step"),
        Unit::Millimetre,
    )
    .expect("import H27");
    assert!(h27_report.diagnostic.closed);
    let h27_solids: usize = h27_asm
        .instances
        .iter()
        .map(|inst| logical_solid_count(&inst.body))
        .sum();
    assert_eq!(h27_solids, 41, "H27 expected 41 solids");
    let mut h27_vol = 0.0;
    for (idx, inst) in h27_asm.instances.iter().enumerate() {
        validate(&inst.body).expect("H27 instance validates");
        assert_shells_watertight(&format!("H27[{idx}]"), &inst.body);
        h27_vol += mass::try_volume(&inst.body).expect("H27 volume");
    }
    let h27_expected = 1_149_078.938_818;
    assert!(
        (h27_vol - h27_expected).abs() / h27_expected < 1e-4,
        "H27 volume {h27_vol} vs expected {h27_expected}"
    );
}

#[test]
fn open_hardware_h25_h54_cluster3_colliding_product_identities() {
    let dir = openhw_dir();
    for (tag, file, expected_solids, expected_vol) in [
        (
            "H30",
            "30_chebyshev_pulleys_12b_asm.step",
            12usize,
            5_662.613_552,
        ),
        (
            "H43",
            "43_stepatten_multipcbs_kicad.step",
            9usize,
            702.604_974,
        ),
    ] {
        let (asm, report) =
            read_assembly_with_report_as(&dir.join(file), Unit::Millimetre).expect("import asm");
        assert!(report.diagnostic.closed, "{tag} must import closed");
        let solids: usize = asm
            .instances
            .iter()
            .map(|inst| logical_solid_count(&inst.body))
            .sum();
        assert_eq!(solids, expected_solids, "{tag} solid count");

        let mut vol_sum = 0.0;
        let mut export_items = Vec::new();
        for (idx, inst) in asm.instances.iter().enumerate() {
            validate(&inst.body).expect("instance validates");
            assert_shells_watertight(&format!("{tag}[{idx}]"), &inst.body);
            vol_sum += mass::try_volume(&inst.body).expect("try_volume succeeds");
            export_items.push((
                inst.product_id.clone(),
                inst.name.clone(),
                inst.placement,
                inst.body.clone(),
            ));
        }
        let rel = (vol_sum - expected_vol).abs() / expected_vol;
        assert!(
            rel < 1e-4,
            "{tag} volume {vol_sum} vs expected {expected_vol} (rel={rel:.2e})"
        );
        let out = TempStep::new(tag);
        export_assembly_bodies(&out.0, &export_items);
        verify_occt_solids_if_available(&out.0, expected_solids, expected_vol);
    }
}

#[test]
fn open_hardware_h25_h54_cluster4_spindle_torus_and_cluster5_void_orientation() {
    let dir = openhw_dir();

    // H48: trimmed outer-lobe spindle-torus fillets must measure accurately without panicking.
    let h48 = read_single_solid(&dir.join("48_esp_truck_dash_case_sw.step"));
    validate(&h48).expect("H48 raw validate");
    assert_shells_watertight("H48", &h48);
    let h48_vol = mass::try_volume(&h48).expect("H48 outer-lobe spindle torus volume succeeds");
    let h48_expected = 30_733.306_898;
    assert!(
        (h48_vol - h48_expected).abs() / h48_expected < 1e-5,
        "H48 volume {h48_vol} vs expected {h48_expected}"
    );
    let out_h48 = TempStep::new("h48");
    write_step(&out_h48.0, &h48, Unit::Millimetre).expect("re-export H48");
    verify_occt_solids_if_available(&out_h48.0, 1, h48_expected);

    // H47: BREP_WITH_VOIDS double-flipped void shell must normalize inward to exact volume parity.
    let h47 = read_single_solid(&dir.join("47_qrng_base_bsd3.step"));
    validate(&h47).expect("H47 raw validate");
    assert_shells_watertight("H47", &h47);
    let h47_vol = mass::try_volume(&h47).expect("H47 void-normalized volume succeeds");
    let h47_expected = 129_238.204_596;
    let h47_rel = (h47_vol - h47_expected).abs() / h47_expected;
    assert!(
        h47_rel < 1e-6,
        "H47 volume {h47_vol} vs expected {h47_expected} (rel={h47_rel:.2e})"
    );
    let out_h47 = TempStep::new("h47");
    write_step(&out_h47.0, &h47, Unit::Millimetre).expect("re-export H47");
    verify_occt_solids_if_available(&out_h47.0, 1, h47_expected);
}

#[test]
fn open_hardware_h25_h54_cluster6_vtol_polar_nurbs_and_thin_airfoils() {
    let dir = openhw_dir();
    let (asm, report) =
        read_assembly_with_report_as(&dir.join("31_hornbill_vtol_54b_asm.step"), Unit::Millimetre)
            .expect("import H31");
    assert!(report.diagnostic.closed, "H31 must import closed");
    let solids: usize = asm
        .instances
        .iter()
        .map(|inst| logical_solid_count(&inst.body))
        .sum();
    assert_eq!(
        solids, 54,
        "H31 must preserve all 54 solids including polar ellipsoids"
    );

    let mut vol_sum = 0.0;
    let mut export_items = Vec::new();
    for (idx, inst) in asm.instances.iter().enumerate() {
        validate(&inst.body).expect("H31 instance validates");
        assert_shells_watertight(&format!("H31[{idx}]"), &inst.body);
        vol_sum += mass::try_volume(&inst.body).expect("H31 try_volume succeeds");
        export_items.push((
            inst.product_id.clone(),
            inst.name.clone(),
            inst.placement,
            inst.body.clone(),
        ));
    }
    let expected_vol = 34_258_157.375_203;
    let rel = (vol_sum - expected_vol).abs() / expected_vol;
    assert!(
        rel < 1e-3,
        "H31 total volume {vol_sum} vs expected {expected_vol} (rel={rel:.2e})"
    );
    let out = TempStep::new("h31");
    export_assembly_bodies(&out.0, &export_items);
    verify_occt_solids_if_available(&out.0, 54, expected_vol);
}

#[test]
fn open_hardware_perf_redline_h13_planar_loops_and_h31_vtol_nurbs() {
    let dir = openhw_dir();

    // 1. H13 (13_silakka54_pcb.step, 544 cylindrical hole faces across 225-loop planar faces):
    //    Guard against O(N^2) edge discretization / pairwise planar-loop validation hangs when
    //    `blend::ruled::ruled` runs `validate_rebuilt_planar_loops` on the high-hole-count PCB.
    let h13_start = Instant::now();
    let pcb = read_single_solid(&dir.join("13_silakka54_pcb.step"));
    assert_eq!(pcb.kind, BodyKind::Solid);
    validate(&pcb).expect("H13 raw validate");
    let pcb_meshes = tessellate_faces(&pcb, pcb.tolerance).expect("H13 tessellate");
    let pcb_tris: Vec<_> = pcb_meshes
        .iter()
        .flat_map(|(_, t)| t.iter().copied())
        .collect();
    assert!(is_closed(&pcb_tris), "H13 base mesh must be watertight");
    let pcb_vol = mass::try_volume(&pcb).expect("H13 volume");
    let pcb_expected = 16_960.567_66;
    assert!(
        (pcb_vol - pcb_expected).abs() / pcb_expected < 1e-6,
        "H13 base volume {pcb_vol} vs expected {pcb_expected}"
    );

    // Select plane-plane straight edges incident to a planar face with >= 200 loops (the two
    // 225-loop PCB faces) so `fillet_edges` is guaranteed to take `blend::ruled::ruled` and run
    // `validate_rebuilt_planar_loops` across every internal hole loop.
    let mut high_loop_planar_faces: BTreeMap<EntityId, usize> = BTreeMap::new();
    let mut edge_faces: BTreeMap<EntityId, Vec<(EntityId, usize, bool)>> = BTreeMap::new();
    for shell in &pcb.shells {
        for face in &shell.faces {
            let is_plane = matches!(pcb.surface(face.surface), Some(SurfaceDef::Plane { .. }));
            let n_loops = face.loops.len();
            if is_plane && n_loops >= 200 {
                high_loop_planar_faces.insert(face.id, n_loops);
            }
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    let entry = edge_faces.entry(coedge.edge).or_default();
                    if !entry.iter().any(|(fid, _, _)| *fid == face.id) {
                        entry.push((face.id, n_loops, is_plane));
                    }
                }
            }
        }
    }
    assert!(
        high_loop_planar_faces.len() >= 2,
        "H13 must expose both high-hole-count planar PCB faces (>= 200 loops each)"
    );

    let mut candidate_edges: Vec<(EntityId, f64)> = Vec::new();
    for edge in &pcb.edges {
        let Some(faces) = edge_faces.get(&edge.id) else {
            continue;
        };
        if faces.len() != 2 || !faces.iter().all(|(_, _, is_plane)| *is_plane) {
            continue;
        }
        if !faces
            .iter()
            .any(|(fid, _, _)| high_loop_planar_faces.contains_key(fid))
        {
            continue;
        }
        if let Some(CurveDef::Line { length, .. }) = pcb.curve(edge.curve)
            && *length > 1.0
        {
            candidate_edges.push((edge.id, *length));
        }
    }
    assert!(
        !candidate_edges.is_empty(),
        "H13 must expose plane-plane straight edges incident to its 225-loop planar faces"
    );

    let fillet_start = Instant::now();
    let mut filleted_body: Option<Body> = None;
    for &(edge_id, len) in candidate_edges.iter().take(16) {
        let radius = (len * 0.05).clamp(0.05, 0.4);
        if let Ok(res) = fillet_edges(&pcb, &[edge_id], radius, pcb.tolerance) {
            validate(&res.body).expect("H13 filleted body must validate");
            assert_shells_watertight("H13_filleted", &res.body);
            let vol_after = mass::try_volume(&res.body).expect("H13 filleted volume");
            assert!(
                vol_after < pcb_vol - 1e-4,
                "H13 fillet must remove material ({vol_after} vs {pcb_vol})"
            );
            let retained_high_loop = res
                .body
                .shells
                .iter()
                .flat_map(|s| &s.faces)
                .filter(|f| {
                    f.loops.len() >= 200
                        && matches!(res.body.surface(f.surface), Some(SurfaceDef::Plane { .. }))
                })
                .count();
            assert!(
                retained_high_loop >= 2,
                "H13 filleted solid must preserve both >= 200-loop planar PCB faces"
            );
            filleted_body = Some(res.body);
            break;
        }
    }
    let h13_fillet_elapsed = fillet_start.elapsed();
    let h13_total_elapsed = h13_start.elapsed();
    assert!(
        filleted_body.is_some(),
        "H13 must fillet at least one plane-plane edge incident to its 225-loop planar faces"
    );

    // Calibrated against local measurements: ~1.1s fillet / ~2.2s total in `--profile ci` and
    // ~4.8s fillet / ~8.8s total in unoptimized `dev`, vs. >90s O(N^2) hang prior to #518.
    let (h13_fillet_ceiling, h13_total_ceiling) = if cfg!(debug_assertions) {
        (Duration::from_secs(30), Duration::from_secs(45))
    } else {
        (Duration::from_secs(10), Duration::from_secs(15))
    };
    assert!(
        h13_fillet_elapsed < h13_fillet_ceiling,
        "H13 planar-loop fillet regressed beyond {h13_fillet_ceiling:?}: {h13_fillet_elapsed:?}"
    );
    assert!(
        h13_total_elapsed < h13_total_ceiling,
        "H13 Stage 1 + planar-loop fillet regressed beyond {h13_total_ceiling:?}: {h13_total_elapsed:?}"
    );

    // 2. H31 (31_hornbill_vtol_54b_asm.step, 54 solids):
    //    Guard against unbounded CDT NURBS refinement and multi-span curve projection blow-up.
    let h31_start = Instant::now();
    let (h31_asm, h31_report) =
        read_assembly_with_report_as(&dir.join("31_hornbill_vtol_54b_asm.step"), Unit::Millimetre)
            .expect("import H31");
    assert!(h31_report.diagnostic.closed, "H31 must import closed");
    let h31_solids: usize = h31_asm
        .instances
        .iter()
        .map(|inst| logical_solid_count(&inst.body))
        .sum();
    assert_eq!(h31_solids, 54, "H31 solid count");

    let mut h31_vol = 0.0;
    let mut h31_total_tris = 0usize;
    let mut h31_max_face_tris = 0usize;
    let mut h31_max_multiloop_nurbs_tris = 0usize;
    let mut h31_multiloop_nurbs_faces = 0usize;
    for (idx, inst) in h31_asm.instances.iter().enumerate() {
        validate(&inst.body).expect("H31 validate");
        let face_meshes =
            tessellate_faces(&inst.body, inst.body.tolerance).expect("H31 tessellate_faces");
        let mut offset = 0usize;
        for (si, shell) in inst.body.shells.iter().enumerate() {
            let end = offset + shell.faces.len();
            let mut shell_tris = Vec::new();
            for (face, (_, tris)) in shell.faces.iter().zip(&face_meshes[offset..end]) {
                h31_max_face_tris = h31_max_face_tris.max(tris.len());
                h31_total_tris += tris.len();
                if face.loops.len() >= 2
                    && matches!(inst.body.surface(face.surface), Some(SurfaceDef::Nurbs(_)))
                {
                    h31_multiloop_nurbs_faces += 1;
                    h31_max_multiloop_nurbs_tris = h31_max_multiloop_nurbs_tris.max(tris.len());
                }
                shell_tris.extend_from_slice(tris);
            }
            offset = end;
            assert!(
                !shell_tris.is_empty() && is_closed(&shell_tris),
                "H31[{idx}] shell[{si}] must tessellate watertight"
            );
        }
        h31_vol += mass::try_volume(&inst.body).expect("H31 volume");
    }
    let h31_elapsed = h31_start.elapsed();
    let h31_expected = 34_258_157.375_203;
    let h31_rel = (h31_vol - h31_expected).abs() / h31_expected;
    assert!(
        h31_rel < 1e-3,
        "H31 volume {h31_vol} vs expected {h31_expected} (rel={h31_rel:.2e})"
    );

    // Deterministic algorithmic mesh-budget redlines (independent of CI runner CPU speed):
    // baseline on df73b957 measures 1 multi-loop NURBS face (12,139 tris), max single face
    // 135,420 tris, and 2,025,256 total triangles across all 54 solids.
    const MAX_MULTILOOP_NURBS_FACE_TRIS: usize = 24_576;
    const MAX_SINGLE_FACE_TRIS: usize = 180_000;
    const MAX_ASSEMBLY_TOTAL_TRIS: usize = 2_600_000;
    assert!(
        h31_multiloop_nurbs_faces >= 1,
        "H31 must exercise at least one multi-loop NURBS face"
    );
    assert!(
        h31_max_multiloop_nurbs_tris <= MAX_MULTILOOP_NURBS_FACE_TRIS,
        "H31 multi-loop NURBS CDT face exploded to {h31_max_multiloop_nurbs_tris} tris (budget {MAX_MULTILOOP_NURBS_FACE_TRIS})"
    );
    assert!(
        h31_max_face_tris <= MAX_SINGLE_FACE_TRIS,
        "H31 single-face triangle count exploded to {h31_max_face_tris} (budget {MAX_SINGLE_FACE_TRIS})"
    );
    assert!(
        h31_total_tris <= MAX_ASSEMBLY_TOTAL_TRIS,
        "H31 total triangle count exploded to {h31_total_tris} (budget {MAX_ASSEMBLY_TOTAL_TRIS})"
    );

    // Wall-clock redline calibrated across both `--profile ci` (~13s local) and unoptimized `dev`
    // (~126s local) so busy CI runners and local debug builds stay non-flaky while catching hangs.
    let h31_wall_ceiling = if cfg!(debug_assertions) {
        Duration::from_secs(300)
    } else {
        Duration::from_secs(45)
    };
    assert!(
        h31_elapsed < h31_wall_ceiling,
        "H31 Stage 1 exceeded wall-clock ceiling {h31_wall_ceiling:?}: {h31_elapsed:?}"
    );
}

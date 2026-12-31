//! Regression suite for the 50-case clean-provenance Wild STEP benchmark (`fixtures/exchange/wild-step/`).
//!
//! Verifies:
//! 1. All 50 pinned STEP fixture SHA-256 digests match `fixtures/exchange/wild-step/sha256sums.txt`.
//! 2. Root Cause #1 (`W26` lofted square-to-circle NURBS solid): fast import, validation,
//!    watertightness, edge fillet without quadratic PCurve timeout, HLR sheet, and STEP re-export.
//! 3. Root Cause #2a (`W33` off-axis bored sphere): exact positive trimmed-sphere volume via
//!    Stokes' theorem (`14790.703 mm³` vs previous `-1603.8 mm³`), watertightness, HLR, re-export.
//! 4. Root Cause #2b (`W30` hollow extruded elliptical duct with NURBS inner rims): conforming
//!    `edge_cache` tessellation (`is_closed == true`), volume parity, HLR, and STEP re-export.
//! 5. Exact `HYPERBOLA` conic closure (`W05` hex flange nut): import, validate, watertight
//!    tessellation, OCCT 7.9.3 volume parity, 4-view HLR, and STEP round-trip.
//! 6. W20 swept spline handle retains its volume, area and watertight mesh on reimport.
//! 7. When `CADIO_STEP_READER` is set, independent Open CASCADE 7.9 readback certifies re-exports.

#![allow(clippy::expect_used, reason = "integration test assertions")]

use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use cadio_exchange::step::{read_step_with_report_as, write_step};
use cadio_exchange::svg::svg_sheet;
use cadio_kernel::blend::fillet_edges;
use cadio_kernel::hlr::orthographic_sheet;
use cadio_kernel::shell::{shell, shell_faces};
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mass, tessellate};
use cadio_model::commands::ShellParams;
use cadio_model::{BodyKind, SurfaceDef, Unit};

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn wild_step_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/exchange/wild-step")
}

struct TempStep(PathBuf);

impl TempStep {
    fn new(tag: &str) -> Self {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cadio-wild-step-reg-{tag}-{}-{seq}.step",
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

fn verify_occt_if_available(step_path: &Path, expected_vol: f64) {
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
    assert_eq!(solid_lines.len(), 1, "expected 1 solid in OCCT readback");
    let vol: f64 = solid_lines[0]
        .split_whitespace()
        .nth(13)
        .expect("volume column")
        .parse()
        .expect("parse volume");
    let rel = (vol - expected_vol).abs() / expected_vol.abs().max(1e-9);
    assert!(
        rel <= 1e-3,
        "OCCT readback volume {vol} diverged from expected {expected_vol} (rel={rel:.2e})"
    );
}

#[test]
fn wild_step_50_manifest_sha256_digests_match() {
    let dir = wild_step_dir();
    let raw = fs::read_to_string(dir.join("sha256sums.txt")).expect("read sha256sums.txt");
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 50, "expected exactly 50 wild STEP fixtures");
    for line in lines {
        let mut parts = line.split_whitespace();
        let expected = parts.next().expect("digest");
        let file = parts.next().expect("filename");
        let actual = sha256_hex(&dir.join(file));
        assert_eq!(actual, expected, "SHA-256 mismatch for {file}");
    }
}

#[test]
fn wild_step_w20_spline_handle_preserves_mass_and_closed_mesh_on_roundtrip() {
    // Independent integration over the rational control net and planar caps.
    // OCCT and SolidCraft agree. The closed triangle mesh undercounts by 1.94 mm³.
    const VOLUME: f64 = 1_863.046_376_45;
    const AREA: f64 = 1_228.743_903_66;
    let read_handle = |path: &Path| {
        let (body, report) = read_step_with_report_as(path, Unit::Millimetre).expect("import W20");
        assert_eq!(body.kind, BodyKind::Solid);
        assert!(report.diagnostic.closed);
        validate(&body).expect("W20 validates");
        let mesh = tessellate(&body, body.tolerance).expect("tessellate W20");
        assert!(is_closed(&mesh), "W20 mesh must be watertight");
        let volume = mass::try_volume(&body).expect("W20 volume");
        let area = mass::try_area(&body).expect("W20 area");
        assert!((volume - VOLUME).abs() < 1e-6, "W20 volume {volume}");
        assert!((area - AREA).abs() < 1e-6, "W20 area {area}");
        body
    };
    let body = read_handle(&wild_step_dir().join("20_spline_swept_handle.step"));
    let out = TempStep::new("w20");
    write_step(&out.0, &body, Unit::Millimetre).expect("re-export W20");
    read_handle(&out.0);
    verify_occt_if_available(&out.0, VOLUME);
}

#[test]
fn wild_step_w33_bored_sphere_measures_exact_positive_volume_hlr_and_roundtrips() {
    let path = wild_step_dir().join("33_sphere_with_bore.step");
    let (body, report) = read_step_with_report_as(&path, Unit::Millimetre).expect("import W33");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    validate(&body).expect("W33 validates");

    let tris = tessellate(&body, body.tolerance).expect("tessellate W33");
    assert!(is_closed(&tris), "W33 mesh must be watertight");

    let expected_vol = 14790.7031753;
    let vol = mass::volume(&body);
    let rel = (vol - expected_vol).abs() / expected_vol;
    assert!(
        rel < 1e-6,
        "W33 trimmed sphere volume {vol} vs expected {expected_vol} (rel={rel:.2e})"
    );

    let sheet = orthographic_sheet(&[("w33", &body)], body.tolerance);
    assert!(!sheet.front.is_empty() && !sheet.top.is_empty() && !sheet.iso.is_empty());
    let svg = svg_sheet(&sheet, "W33", Unit::Millimetre);
    assert!(svg.contains("<svg") && !svg.contains("NaN"));

    let out = TempStep::new("w33");
    write_step(&out.0, &body, Unit::Millimetre).expect("re-export W33");
    verify_occt_if_available(&out.0, expected_vol);
}

#[test]
fn wild_step_w30_elliptical_extrusion_duct_tessellates_watertight_and_roundtrips() {
    let path = wild_step_dir().join("30_swept_elliptical_duct.step");
    let (body, report) = read_step_with_report_as(&path, Unit::Millimetre).expect("import W30");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    validate(&body).expect("W30 validates");

    let tris = tessellate(&body, body.tolerance).expect("tessellate W30");
    assert!(
        is_closed(&tris),
        "W30 NURBS-rimmed elliptical extrusion duct must tessellate watertight"
    );

    let expected_vol = 4976.34237487;
    let vol = mass::volume(&body);
    let rel = (vol - expected_vol).abs() / expected_vol;
    assert!(
        rel < 1e-3,
        "W30 volume {vol} vs expected {expected_vol} (rel={rel:.2e})"
    );

    let sheet = orthographic_sheet(&[("w30", &body)], body.tolerance);
    assert!(!sheet.front.is_empty() && !sheet.top.is_empty() && !sheet.right.is_empty());

    let out = TempStep::new("w30");
    write_step(&out.0, &body, Unit::Millimetre).expect("re-export W30");
    verify_occt_if_available(&out.0, expected_vol);
}

#[test]
fn wild_step_w26_lofted_nurbs_imports_fillets_draws_and_roundtrips() {
    let path = wild_step_dir().join("26_lofted_square_to_circle.step");
    let (body, report) = read_step_with_report_as(&path, Unit::Millimetre).expect("import W26");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed);
    validate(&body).expect("W26 validates");

    let tris = tessellate(&body, body.tolerance).expect("tessellate W26");
    assert!(is_closed(&tris), "W26 mesh must be watertight");

    let expected_vol = 14955.1397552;
    let vol = mass::volume(&body);
    assert!(
        (vol - expected_vol).abs() / expected_vol < 1e-6,
        "W26 volume {vol} vs expected {expected_vol}"
    );

    // At least one edge fillet must succeed cleanly, remain watertight, and measure smaller volume.
    let (_filleted, filleted_vol) = body
        .edges
        .iter()
        .take(16)
        .find_map(|e| {
            let res = fillet_edges(&body, &[e.id], 0.5, body.tolerance).ok()?;
            validate(&res.body).ok()?;
            let ft = tessellate(&res.body, res.body.tolerance).ok()?;
            if !is_closed(&ft) {
                return None;
            }
            let v = mass::try_volume(&res.body).ok()?;
            Some((res.body, v))
        })
        .expect("W26 should admit a valid watertight measurable edge fillet");
    assert!(filleted_vol < vol);

    let sheet = orthographic_sheet(&[("w26", &body)], body.tolerance);
    assert!(!sheet.front.is_empty() && !sheet.iso.is_empty());

    let out = TempStep::new("w26");
    write_step(&out.0, &body, Unit::Millimetre).expect("re-export W26");
    verify_occt_if_available(&out.0, expected_vol);
}

#[test]
fn wild_step_w05_hex_flange_nut_hyperbola_imports_validates_draws_and_roundtrips() {
    let path = wild_step_dir().join("05_hex_flange_nut.step");
    let (body, report) = read_step_with_report_as(&path, Unit::Millimetre).expect("import W05");
    assert_eq!(body.kind, BodyKind::Solid);
    assert!(report.diagnostic.closed, "W05 must import closed");
    validate(&body).expect("W05 validates without healing");

    let tris = tessellate(&body, body.tolerance).expect("tessellate W05");
    assert!(is_closed(&tris), "W05 mesh must be watertight");

    let expected_vol = 5_349.204_668_66;
    let vol = mass::try_volume(&body).expect("W05 volume");
    let rel = (vol - expected_vol).abs() / expected_vol;
    assert!(
        rel < 1e-5,
        "W05 hyperbola hex nut volume {vol} vs expected {expected_vol} (rel={rel:.2e})"
    );

    let sheet = orthographic_sheet(&[("w05", &body)], body.tolerance);
    assert!(
        !sheet.front.is_empty()
            && !sheet.top.is_empty()
            && !sheet.right.is_empty()
            && !sheet.iso.is_empty()
    );
    let svg = svg_sheet(&sheet, "W05", Unit::Millimetre);
    assert!(svg.contains("<svg") && !svg.contains("NaN"));

    let out = TempStep::new("w05");
    write_step(&out.0, &body, Unit::Millimetre).expect("re-export W05");
    let (reimported, re_report) =
        read_step_with_report_as(&out.0, Unit::Millimetre).expect("re-import W05");
    assert!(re_report.diagnostic.closed);
    validate(&reimported).expect("re-imported W05 validates");
    let re_vol = mass::try_volume(&reimported).expect("re-imported W05 volume");
    assert!((re_vol - expected_vol).abs() / expected_vol < 1e-5);
    verify_occt_if_available(&out.0, expected_vol);
}

#[test]
fn wild_step_w16_w17_toroidal_pipe_elbows_shell_cleanly_and_roundtrip() {
    for (tag, file, wall) in [
        ("w16", "16_elbow_pipe_90deg.step", 1.0),
        ("w17", "17_hollow_elbow_tube.step", 0.5),
    ] {
        let path = wild_step_dir().join(file);
        let (body, report) = read_step_with_report_as(&path, Unit::Millimetre).expect("import");
        assert_eq!(body.kind, BodyKind::Solid);
        assert!(report.diagnostic.closed, "{tag} must import closed");
        validate(&body).expect("raw validate");
        let orig_vol = mass::try_volume(&body).expect("original volume");

        // Open one planar end-cap face of the 90-degree horizontal elbow: the opposite cap plane
        // shifts parallel to the torus meridian, making its offset intersection non-circular so
        // `shell::offset` must fall back to exact intersection NURBS fitting.
        let open_cap = body
            .shells
            .iter()
            .flat_map(|s| &s.faces)
            .find(|f| matches!(body.surface(f.surface), Some(SurfaceDef::Plane { .. })))
            .expect("elbow has planar end-cap face")
            .id;
        let shelled =
            shell_faces(&body, &[open_cap], wall, body.tolerance).expect("toroidal elbow shell");
        assert_eq!(shelled.kind, BodyKind::Solid);
        validate(&shelled).expect("shelled toroidal elbow validates");
        let tris = tessellate(&shelled, shelled.tolerance).expect("tessellate shelled elbow");
        assert!(
            is_closed(&tris),
            "{tag} shelled toroidal elbow must tessellate watertight"
        );
        let shelled_vol = mass::try_volume(&shelled).expect("shelled volume");
        assert!(
            shelled_vol > 0.0 && shelled_vol < orig_vol,
            "{tag} shelled volume {shelled_vol} must be positive and smaller than {orig_vol}"
        );

        let out = TempStep::new(tag);
        write_step(&out.0, &shelled, Unit::Millimetre).expect("re-export shelled elbow");
        verify_occt_if_available(&out.0, shelled_vol);
    }

    // Also certify closed hollow shelling (BREP_WITH_VOIDS) on W16 through OCCT 7.9 readback.
    let (w16, _) = read_step_with_report_as(
        &wild_step_dir().join("16_elbow_pipe_90deg.step"),
        Unit::Millimetre,
    )
    .expect("import W16");
    let closed_params = ShellParams::new("elbow_closed", 1.0, Some("none".to_owned()));
    let closed_shelled = shell(&w16, &closed_params, w16.tolerance).expect("closed W16 shell");
    validate(&closed_shelled).expect("closed shelled W16 validates");
    let closed_vol = mass::try_volume(&closed_shelled).expect("closed W16 volume");
    let out_closed = TempStep::new("w16_closed");
    write_step(&out_closed.0, &closed_shelled, Unit::Millimetre).expect("re-export closed W16");
    verify_occt_if_available(&out_closed.0, closed_vol);
}

#![allow(clippy::expect_used, reason = "integration test fixtures fail fast")]
use std::f64::consts::PI;

use cadio_design::stdlib::{
    StdlibError, ball_bearing, hex_bolt, snap_cantilever, socket_head_cap_screw, t_slot_extrusion,
    washer,
};
use cadio_design::{Part, Placement, eval_rust_dsl, lift_document, mm};
use cadio_kernel::mass;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, mesh_volume, tessellate};
use cadio_model::{Body, Tolerance, Unit};

fn assert_closed_brep(body: &Body, label: &str) -> (f64, [f64; 3], [f64; 3]) {
    validate(body).unwrap_or_else(|e| panic!("{label}: B-Rep validate failed: {e:?}"));
    let tris = tessellate(body, Tolerance::default())
        .unwrap_or_else(|e| panic!("{label}: tessellate failed: {e}"));
    assert!(is_closed(&tris), "{label}: mesh is not closed");
    let m_vol = mesh_volume(&tris);
    let b_vol = mass::volume(body);
    assert!(
        b_vol > 0.0,
        "{label}: expected positive volume, got {b_vol}"
    );
    assert!(m_vol > 0.0, "{label}: expected positive mesh volume");
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for tri in &tris {
        for p in [tri.a, tri.b, tri.c] {
            let coords = [p.x, p.y, p.z];
            for axis in 0..3 {
                min[axis] = min[axis].min(coords[axis]);
                max[axis] = max[axis].max(coords[axis]);
            }
        }
    }
    (b_vol, min, max)
}

fn assert_deterministic(a: &Part, b: &Part, label: &str) {
    assert_eq!(
        a.program(Unit::Millimetre).program,
        b.program(Unit::Millimetre).program,
        "{label}: document program is not deterministic"
    );
    let ba = a.body().expect("part a builds");
    let bb = b.body().expect("part b builds");
    assert_eq!(ba.face_count(), bb.face_count(), "{label}: face count");
    assert_eq!(ba.edges.len(), bb.edges.len(), "{label}: edge count");
    assert!(
        (mass::volume(&ba) - mass::volume(&bb)).abs() < 1e-6,
        "{label}: volume mismatch"
    );
}

#[test]
fn hex_bolt_closed_brep_volume_bounds_and_placement() {
    let d = 6.0;
    let len = 20.0;
    let head_h = 4.0;
    let bolt = hex_bolt("m6_bolt", d, len, head_h, Placement::origin()).expect("m6 hex bolt");
    let bolt2 = hex_bolt("m6_bolt", d, len, head_h, Placement::origin()).expect("deterministic");
    assert_deterministic(&bolt, &bolt2, "hex_bolt");

    let body = bolt.body().expect("hex_bolt builds");
    let (vol, min, max) = assert_closed_brep(&body, "hex_bolt");

    let af = 1.6 * d;
    let r_head = af / 3.0_f64.sqrt();
    let hex_area = (3.0 * 3.0_f64.sqrt() / 2.0) * r_head * r_head;
    let expected_vol = hex_area * head_h + PI * (d * 0.5).powi(2) * len;
    assert!(
        (vol - expected_vol).abs() / expected_vol < 1e-3,
        "hex_bolt volume {vol} vs expected {expected_vol}"
    );
    assert!((min[2] - (-len)).abs() < 0.05, "min z {}", min[2]);
    assert!((max[2] - head_h).abs() < 0.05, "max z {}", max[2]);
    assert!(
        (max[0] - r_head).abs() < 0.05 && (min[0] + r_head).abs() < 0.05,
        "x bounds [{}, {}] vs +/-{r_head}",
        min[0],
        max[0]
    );

    let shifted = hex_bolt(
        "m6_bolt_shifted",
        d,
        len,
        head_h,
        Placement::at(mm(15.0), mm(-10.0), mm(5.0)),
    )
    .expect("shifted hex_bolt");
    let s_body = shifted.body().expect("shifted hex_bolt builds");
    let (s_vol, s_min, s_max) = assert_closed_brep(&s_body, "hex_bolt_shifted");
    assert!((s_vol - vol).abs() / vol < 1e-4);
    assert!((s_min[0] - (min[0] + 15.0)).abs() < 0.05);
    assert!((s_max[2] - (max[2] + 5.0)).abs() < 0.05);
}

#[test]
fn socket_head_cap_screw_closed_brep_and_recessed_pocket() {
    let hd = 10.0;
    let hh = 6.0;
    let sd = 6.0;
    let len = 18.0;
    let sw = 5.0;

    let shcs = socket_head_cap_screw("m6_shcs", hd, hh, sd, len, sw, Placement::origin())
        .expect("m6 shcs");
    let body = shcs.body().expect("shcs builds");
    let (vol, min, max) = assert_closed_brep(&body, "socket_head_cap_screw");

    let r_sock = sw / 3.0_f64.sqrt();
    let hex_area = (3.0 * 3.0_f64.sqrt() / 2.0) * r_sock * r_sock;
    let pocket_depth = 0.6 * hh;
    // 32-sided head polygon approximates circular head within ~0.64%.
    let r_head = hd * 0.5;
    let head_area = 0.5 * 32.0 * r_head * r_head * (2.0 * PI / 32.0).sin();
    let expected_vol = head_area * hh + PI * (sd * 0.5).powi(2) * len - hex_area * pocket_depth;
    assert!(
        (vol - expected_vol).abs() / expected_vol < 1e-3,
        "shcs volume {vol} vs expected {expected_vol}"
    );
    assert!((min[2] - (-len)).abs() < 0.05);
    assert!((max[2] - hh).abs() < 0.05);
}

#[test]
fn washer_closed_brep_exact_annulus_mass_and_bounds() {
    let id = 6.4;
    let od = 12.0;
    let t = 1.6;
    let w = washer("m6_washer", id, od, t, Placement::origin()).expect("m6 washer");
    let body = w.body().expect("washer builds");
    let (vol, min, max) = assert_closed_brep(&body, "washer");

    let expected_vol = PI * ((od * 0.5).powi(2) - (id * 0.5).powi(2)) * t;
    assert!(
        (vol - expected_vol).abs() / expected_vol < 1e-3,
        "washer volume {vol} vs expected {expected_vol}"
    );
    assert!((min[2] - 0.0).abs() < 0.05);
    assert!((max[2] - t).abs() < 0.05);
    assert!((max[0] - od * 0.5).abs() < 0.1);
}

#[test]
fn ball_bearing_closed_brep_stepped_rings_and_bounds() {
    let bore = 8.0;
    let outer = 22.0;
    let width = 7.0;
    let brg =
        ball_bearing("bearing_608", bore, outer, width, Placement::origin()).expect("608 bearing");
    let body = brg.body().expect("bearing builds");
    let (vol, min, max) = assert_closed_brep(&body, "ball_bearing");

    // Solid cylinder minus bore would exceed bearing volume because of recessed raceway pockets.
    let solid_annulus = PI * ((outer * 0.5).powi(2) - (bore * 0.5).powi(2)) * width;
    assert!(
        vol > 0.4 * solid_annulus && vol < solid_annulus,
        "bearing volume {vol} should reflect raceway pockets (< {solid_annulus})"
    );
    assert!((min[2] - 0.0).abs() < 0.05);
    assert!((max[2] - width).abs() < 0.05);
    assert!((max[0] - outer * 0.5).abs() < 0.1);
}

#[test]
fn t_slot_extrusion_closed_brep_2020_bounds_and_determinism() {
    let size = 20.0;
    let len = 100.0;
    let a = t_slot_extrusion("rail_2020", size, len, Placement::origin()).expect("2020 rail");
    let b = t_slot_extrusion("rail_2020", size, len, Placement::origin()).expect("deterministic");
    assert_deterministic(&a, &b, "t_slot_extrusion");

    let body = a.body().expect("t_slot builds");
    let (vol, min, max) = assert_closed_brep(&body, "t_slot_extrusion");
    assert!(vol > 0.25 * size * size * len && vol < size * size * len);
    assert!((min[0] + size * 0.5).abs() < 0.05);
    assert!((max[0] - size * 0.5).abs() < 0.05);
    assert!((min[1] + size * 0.5).abs() < 0.05);
    assert!((max[1] - size * 0.5).abs() < 0.05);
    assert!((min[2] - 0.0).abs() < 0.05);
    assert!((max[2] - len).abs() < 0.05);
}

#[test]
fn snap_cantilever_closed_brep_volume_and_bounds() {
    let len = 14.0;
    let width = 5.0;
    let thick = 1.6;
    let hd = 2.5;
    let hh = 1.4;
    let snap = snap_cantilever("snap_clip", len, width, thick, hd, hh, Placement::origin())
        .expect("snap cantilever");
    let body = snap.body().expect("snap cantilever builds");
    let (vol, min, max) = assert_closed_brep(&body, "snap_cantilever");

    let expected_area = len * thick + 0.675 * hd * hh;
    let expected_vol = expected_area * width;
    assert!(
        (vol - expected_vol).abs() / expected_vol < 1e-3,
        "snap volume {vol} vs expected {expected_vol}"
    );
    assert!((min[0] - 0.0).abs() < 0.05);
    assert!((max[0] - len).abs() < 0.05);
    assert!((min[1] + width * 0.5).abs() < 0.05);
    assert!((max[1] - width * 0.5).abs() < 0.05);
    assert!((min[2] - 0.0).abs() < 0.05);
    assert!((max[2] - (thick + hh)).abs() < 0.05);
}

#[test]
fn stdlib_refuses_invalid_and_degenerate_parameters() {
    let cases: Vec<Result<Part, StdlibError>> = vec![
        hex_bolt("", 6.0, 20.0, 4.0, Placement::origin()),
        hex_bolt("bad/name", 6.0, 20.0, 4.0, Placement::origin()),
        hex_bolt("b", 0.0, 20.0, 4.0, Placement::origin()),
        hex_bolt("b", 6.0, -5.0, 4.0, Placement::origin()),
        hex_bolt("b", 6.0, 20.0, f64::NAN, Placement::origin()),
        socket_head_cap_screw("s", 5.0, 5.0, 6.0, 15.0, 3.0, Placement::origin()),
        socket_head_cap_screw("s", 8.0, 5.0, 5.0, 15.0, 7.5, Placement::origin()),
        washer("w", 10.0, 10.0, 1.5, Placement::origin()),
        washer("w", 12.0, 8.0, 1.5, Placement::origin()),
        washer("w", 4.0, 8.0, 0.0, Placement::origin()),
        ball_bearing("br", 10.0, 10.0, 5.0, Placement::origin()),
        ball_bearing("br", 8.0, 22.0, -1.0, Placement::origin()),
        t_slot_extrusion("ts", 0.0, 100.0, Placement::origin()),
        t_slot_extrusion("ts", 20.0, f64::INFINITY, Placement::origin()),
        snap_cantilever("sc", 5.0, 4.0, 1.5, 5.0, 1.0, Placement::origin()),
        snap_cantilever("sc", 10.0, 0.0, 1.5, 2.0, 1.0, Placement::origin()),
    ];
    for result in cases {
        assert!(result.is_err(), "expected parameter refusal, got Ok");
    }
}

#[test]
fn stdlib_parts_lift_and_eval_in_rust_dsl() {
    let parts = [
        hex_bolt("bolt", 6.0, 16.0, 4.0, Placement::origin()).unwrap(),
        socket_head_cap_screw("shcs", 10.0, 6.0, 6.0, 16.0, 5.0, Placement::origin()).unwrap(),
        washer("washer", 6.4, 12.0, 1.6, Placement::origin()).unwrap(),
        ball_bearing("bearing", 8.0, 22.0, 7.0, Placement::origin()).unwrap(),
        t_slot_extrusion("rail", 20.0, 60.0, Placement::origin()).unwrap(),
        snap_cantilever("snap", 14.0, 5.0, 1.6, 2.5, 1.4, Placement::origin()).unwrap(),
    ];
    for part in &parts {
        let doc = part.program(Unit::Millimetre);
        let lifted = lift_document(&doc);
        assert!(
            lifted.is_complete(),
            "{}: unlifted records: {:?}",
            part.name(),
            lifted.unlifted
        );
        let evaluated = eval_rust_dsl(&lifted.source)
            .unwrap_or_else(|e| panic!("{}: eval_rust_dsl failed: {e}", part.name()));
        let rebuilt = evaluated.parts[0]
            .body()
            .unwrap_or_else(|e| panic!("{}: rebuilt body failed: {e:?}", part.name()));
        assert_closed_brep(&rebuilt, part.name());
    }
}

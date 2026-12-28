//! Behavioral tests for Phase 2 DSL: `#[param]`, `Axis`, named mechanical anchors on `Part` /
//! `Assembly`, `Assembly::build` with typed `InstanceRef` / `SubAssemblyRef` / `AnchorRef`,
//! declarative kinematic joints, and closed-loop slider-crank + articulated link-rod solving.

#![allow(clippy::expect_used, reason = "test fixtures")]

use std::collections::BTreeMap;

use cadio_design::prelude::*;
use cadio_design::{eval_rust_dsl, eval_rust_dsl_with_overrides};
use cadio_model::commands::OccurrenceParams;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn norm(v: [f64; 3]) -> f64 {
    dot(v, v).sqrt()
}

fn find_occurrence(doc: &cadio_model::Document, id: &str) -> OccurrenceParams {
    let rec = doc
        .program
        .iter()
        .find(|r| r.id == id && r.command == cadio_model::commands::OCCURRENCE)
        .unwrap_or_else(|| panic!("missing occurrence `{id}`"));
    serde_json::from_value(rec.params.clone()).expect("valid occurrence params")
}

#[test]
fn part_and_builder_anchors_compute_orthonormal_frames() {
    let part = Part::build("crankshaft", |p| {
        p.cylinder("journal", 8.0.mm(), 30.0.mm());
        p.anchor("main_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        p.anchor("crankpin", [0.0, 13.0, 0.0], Axis::NegZ);
        p.anchor("oil_port", [5.0.mm(), 0.0.mm(), 10.0.mm()], [1.0, 1.0, 0.0]);
    });

    let main = part.get_anchor("main_axis").expect("main_axis");
    assert_eq!(main.origin, [0.0, 0.0, 0.0]);
    assert_eq!(main.normal, [0.0, 0.0, 1.0]);
    assert_eq!(main.ref_axis, [1.0, 0.0, 0.0]);

    let pin = part.get_anchor("crankpin").expect("crankpin");
    assert_eq!(pin.origin, [0.0, 13.0, 0.0]);
    assert_eq!(pin.normal, [0.0, 0.0, -1.0]);
    assert!(dot(pin.normal, pin.ref_axis).abs() < 1e-12);
    assert!((norm(pin.ref_axis) - 1.0).abs() < 1e-12);

    let port = part.get_anchor("oil_port").expect("oil_port");
    assert!((norm(port.normal) - 1.0).abs() < 1e-12);
    assert!((norm(port.ref_axis) - 1.0).abs() < 1e-12);
    assert!(dot(port.normal, port.ref_axis).abs() < 1e-12);

    // Fluent Part::anchor also works identically.
    let fluent = Part::new("hub")
        .cylinder("body", 10.0.mm(), 5.0.mm())
        .anchor("bore", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::NegY);
    let bore = fluent.get_anchor("bore").expect("bore");
    assert_eq!(bore.normal, [0.0, -1.0, 0.0]);
    assert!(dot(bore.normal, bore.ref_axis).abs() < 1e-12);
}

#[test]
fn native_assembly_build_anchors_subassembly_and_circular_pattern() {
    let base = Part::build("base", |p| {
        p.cylinder("body", 20.0.mm(), 10.0.mm());
        p.anchor("pivot", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    });
    let arm = Part::build("arm", |p| {
        p.box_("bar", 10.0.mm(), 40.0.mm(), 2.5.mm(), 2.5.mm());
        p.anchor("root", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    });
    let bolt = Part::build("bolt", |p| {
        p.cylinder("shank", 2.0.mm(), 10.0.mm());
    });
    let cyl_liner = Part::build("cyl_liner", |p| {
        p.tube("sleeve", 16.0.mm(), 13.0.mm(), 40.0.mm());
    });

    // Sub-assembly with a non-origin local occurrence and a declared sub-assembly anchor.
    let cyl_unit = Assembly::build("cyl_unit", |u| {
        u.place(&cyl_liner, Placement::at(0.0.mm(), 30.0.mm(), 0.0.mm()));
        u.anchor("bore_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
    });

    let asm = Assembly::try_build("rig", |asm| {
        let b = asm.place(&base, Placement::origin()).grounded();
        let a = asm.place(&arm, Placement::origin());
        let cyl = asm.place_assembly("cyl_0", &cyl_unit, Placement::origin().turned(-72.0.deg()));
        let bolts = asm.pattern_circular(
            &bolt,
            Placement::at(15.0.mm(), 0.0.mm(), 0.0.mm()),
            Axis::Z,
            5,
        );
        assert_eq!(bolts.len(), 5);
        assert_eq!(b.id(), "rig/base#1");
        assert_eq!(a.id(), "rig/arm#1");
        let bore_anchor = cyl
            .anchor("bore_axis")
            .into_topology_anchor()
            .expect("sub-assembly bore_axis");
        // In liner's local frame (liner is at y = +30), sub-assembly origin (0,0,0) is at (0,-30,0).
        assert_eq!(bore_anchor.entity, "rig/cyl_liner#1");
        assert!((bore_anchor.origin[1] - (-30.0)).abs() < 1e-9);

        asm.revolute("hinge", b.anchor("pivot"), a.anchor("root"))
            .driven(45.0.deg());
    })
    .expect("valid rig assembly");

    assert_eq!(asm.grounded(), &["rig/base#1".to_owned()]);
    assert_eq!(asm.occurrences().len(), 8); // base + arm + cyl_liner + 5 bolts
    let leaves = Assembly::try_leaves(std::slice::from_ref(&asm)).expect("solve rig");
    let arm_leaf = leaves
        .iter()
        .find(|l| l.id == "rig/arm#1")
        .expect("arm leaf");
    assert!((arm_leaf.placement.turn() - 45.0).abs() < 1e-6);
}

#[test]
fn dsl_param_attribute_range_and_driven_revolute_binding() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const CRANK_DEG: f64 = 30.0;

#[param]
const BOLT_COUNT: u32 = 4;

pub fn base() -> Part {
    Part::build("base", |p| {
        p.cylinder("body", 20.0.mm(), 8.0.mm());
        p.anchor("axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn rotor() -> Part {
    Part::build("rotor", |p| {
        p.box_("blade", 30.0.mm(), 6.0.mm(), 2.0.mm(), 2.0.mm());
        p.anchor("hub", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn bolt() -> Part {
    Part::build("bolt", |p| {
        p.cylinder("shank", 2.0.mm(), 8.0.mm());
    })
}

pub fn assembly() -> Assembly {
    Assembly::build("turntable", |asm| {
        let b = asm.place(base, Placement::origin()).grounded();
        let r = asm.place(rotor, Placement::origin());
        asm.pattern_circular(bolt, Placement::at(15.0.mm(), 0.0.mm(), 0.0.mm()), Axis::Z, BOLT_COUNT);
        asm.revolute("drive", b.anchor("axis"), r.anchor("hub")).driven(CRANK_DEG);
    })
}
"#;

    let mut evaluated = eval_rust_dsl(source).expect("eval turntable");
    assert_eq!(
        evaluated
            .document
            .parameters
            .get("CRANK_DEG")
            .map(String::as_str),
        Some("30.0")
    );
    assert_eq!(
        evaluated
            .document
            .parameters
            .get("BOLT_COUNT")
            .map(String::as_str),
        Some("4")
    );
    assert_eq!(
        evaluated
            .document
            .bindings
            .get("turntable/mate#0.kind.angle")
            .map(String::as_str),
        Some("CRANK_DEG"),
        "driven revolute angle must bind to CRANK_DEG"
    );

    let rotor = find_occurrence(&evaluated.document, "turntable/rotor#1");
    assert!((rotor.spin - 30.0).abs() < 1e-6);

    // Updating CRANK_DEG in Document::parameters + resolve_bindings drives the mate record.
    evaluated
        .document
        .parameters
        .insert("CRANK_DEG".to_owned(), "125.0".to_owned());
    evaluated
        .document
        .resolve_bindings()
        .expect("resolve bindings");
    let mate_rec = evaluated
        .document
        .program
        .iter()
        .find(|r| r.id == "turntable/mate#0")
        .expect("mate record");
    assert!((mate_rec.params["kind"]["angle"].as_f64().expect("angle") - 125.0).abs() < 1e-9);

    // Out-of-range override is rejected cleanly.
    let mut bad = BTreeMap::new();
    bad.insert("CRANK_DEG".to_owned(), 400.0);
    let err = eval_rust_dsl_with_overrides(source, &bad).expect_err("out of range must fail");
    assert!(err.message.contains("outside declared range"));
}

#[test]
fn dsl_closed_loop_slider_crank_and_articulated_link_rod_sweep() {
    // Miniature radial mechanism:
    // - Crank throw R = 13 mm (at CRANK_DEG = 0, crankpin at (0, 13, 0))
    // - Master rod length L_m = 64 mm (big end (0,0,0), small end (0,64,0), knuckle pin at 18 mm @ 18°)
    // - Cylinder 0 along +Y (90° from +X), Cylinder 1 at 18° from +X (turned -72° from +Y)
    // - Articulated link rod length L_l = 46 mm connecting master rod knuckle pin to piston 1
    // - Fastened spinner mounted to crankshaft flange
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const CRANK_DEG: f64 = 0.0;

const R: f64 = 13.0;
const L_M: f64 = 64.0;
const R_K: f64 = 18.0;
const L_L: f64 = 46.0;

pub fn crankcase() -> Part {
    Part::build("crankcase", |p| {
        p.cylinder("housing", 24.0.mm(), 20.0.mm());
        p.anchor("main_journal", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn crankshaft() -> Part {
    Part::build("crankshaft", |p| {
        p.cylinder("shaft", 6.0.mm(), 30.0.mm());
        p.anchor("main_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        p.anchor("crankpin", [0.0.mm(), R.mm(), 0.0.mm()], Axis::Z);
        p.anchor("prop_flange", [0.0.mm(), 0.0.mm(), 25.0.mm()], Axis::Z);
    })
}

pub fn spinner() -> Part {
    Part::build("spinner", |p| {
        p.cylinder("cone", 10.0.mm(), 12.0.mm());
        p.anchor("base", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn master_rod() -> Part {
    let k_rad = 18.0_f64.to_radians();
    Part::build("master_rod", |p| {
        p.box_("beam", 8.0.mm(), L_M.mm(), 2.0.mm(), 2.0.mm());
        p.anchor("big_end", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        p.anchor("small_end", [0.0.mm(), L_M.mm(), 0.0.mm()], Axis::Z);
        p.anchor(
            "knuckle_1",
            [(R_K * k_rad.cos()).mm(), (R_K * k_rad.sin()).mm(), 0.0.mm()],
            Axis::Z,
        );
    })
}

pub fn link_rod() -> Part {
    Part::build("link_rod", |p| {
        p.box_("beam", 6.0.mm(), L_L.mm(), 2.0.mm(), 2.0.mm());
        p.anchor("big_end", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        p.anchor("small_end", [0.0.mm(), L_L.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn piston() -> Part {
    Part::build("piston", |p| {
        p.cylinder("skirt", 12.0.mm(), 16.0.mm());
        p.anchor("wrist_pin", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
        p.anchor("bore_slide", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
    })
}

pub fn cylinder_liner() -> Part {
    Part::build("cylinder_liner", |p| {
        p.tube("sleeve", 15.0.mm(), 12.5.mm(), 45.0.mm());
    })
}

fn cylinder_unit(idx: usize) -> Assembly {
    let offset_y = 55.0 + (idx as f64) * 0.0;
    Assembly::build("cyl_unit", |u| {
        u.place(cylinder_liner, Placement::at(0.0.mm(), offset_y.mm(), 0.0.mm()));
        u.anchor("bore_axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Y);
    })
}

pub fn radial_mini() -> Assembly {
    Assembly::build("radial_mini", |asm| {
        let case = asm.place(crankcase, Placement::origin()).grounded();
        let crank = asm.place(crankshaft, Placement::origin());
        let spin = asm.place(spinner, Placement::at(0.0.mm(), 0.0.mm(), 25.0.mm()));

        let cyl0 = asm
            .place_assembly("cyl_0", cylinder_unit(0), Placement::origin())
            .grounded();
        let cyl1 = asm
            .place_assembly("cyl_1", cylinder_unit(1), Placement::origin().turned(-72.0.deg()))
            .grounded();

        let master = asm.place(master_rod, Placement::at(0.0.mm(), R.mm(), 0.0.mm()));
        let p0 = asm.place(piston, Placement::at(0.0.mm(), (R + L_M).mm(), 0.0.mm()));

        let a1 = 18.0_f64.to_radians();
        let l1 = asm.place(
            link_rod,
            Placement::at((R_K * a1.cos()).mm(), (R + R_K * a1.sin()).mm(), 0.0.mm())
                .turned(-72.0.deg()),
        );
        let p1 = asm.place(
            piston,
            Placement::at((62.0 * a1.cos()).mm(), (62.0 * a1.sin()).mm(), 0.0.mm())
                .turned(-72.0.deg()),
        );

        asm.revolute("crank_drive", case.anchor("main_journal"), crank.anchor("main_axis"))
            .driven(CRANK_DEG);
        asm.fastened("spinner_mount", crank.anchor("prop_flange"), spin.anchor("base"));

        // Master rod slider-crank loop (cylinder 0 along +Y)
        asm.revolute("master_big_end", crank.anchor("crankpin"), master.anchor("big_end"))
            .free();
        asm.revolute("master_small_end", master.anchor("small_end"), p0.anchor("wrist_pin"))
            .free();
        asm.slider("piston_0_bore", cyl0.anchor("bore_axis"), p0.anchor("bore_slide"))
            .free();

        // Articulated link rod loop (cylinder 1 at 18° from +X)
        asm.revolute("link_1_big_end", master.anchor("knuckle_1"), l1.anchor("big_end"))
            .free();
        asm.revolute("link_1_small_end", l1.anchor("small_end"), p1.anchor("wrist_pin"))
            .free();
        asm.slider("piston_1_bore", cyl1.anchor("bore_axis"), p1.anchor("bore_slide"))
            .free();
    })
}
"#;

    let r = 13.0_f64;
    let l_m = 64.0_f64;
    let r_k = 18.0_f64;
    let l_l = 46.0_f64;

    for crank_deg in [0.0_f64, 72.0, 144.0] {
        let mut overrides = BTreeMap::new();
        overrides.insert("CRANK_DEG".to_owned(), crank_deg);
        let evaluated = eval_rust_dsl_with_overrides(source, &overrides)
            .unwrap_or_else(|e| panic!("eval failed at {crank_deg}°: {e}"));

        // Analytical master-rod slider-crank solution:
        // Crankpin at (-R sin θ, R cos θ) for CCW rotation about +Z from (0, R).
        let theta = crank_deg.to_radians();
        let cx = -r * theta.sin();
        let cy = r * theta.cos();
        let expected_p0_y = cy + (l_m * l_m - cx * cx).sqrt();

        let p0 = find_occurrence(&evaluated.document, "radial_mini/piston#1");
        assert!(
            p0.x.abs() < 1e-4,
            "at {crank_deg}°: piston 0 x should be 0, got {}",
            p0.x
        );
        assert!(
            (p0.y - expected_p0_y).abs() < 1e-4,
            "at {crank_deg}°: piston 0 y expected {expected_p0_y:.6}, got {:.6}",
            p0.y
        );

        // Analytical articulated link rod solution for cylinder 1 along u = (cos 18°, sin 18°):
        // R_z(phi) * (0, 1) = (-sin(phi), cos(phi)) = (-cx / L_m, (y - cy) / L_m), so sin(phi) = cx / L_m.
        let master_phi = cx.atan2(expected_p0_y - cy); // CCW rotation of master rod from +Y
        let k_local_angle = 18.0_f64.to_radians();
        let k_world_angle = k_local_angle + master_phi;
        let kx = cx + r_k * k_world_angle.cos();
        let ky = cy + r_k * k_world_angle.sin();
        let (sa, ca) = k_local_angle.sin_cos();
        let s_par = kx * ca + ky * sa;
        let s_perp = -kx * sa + ky * ca;
        let expected_s1 = s_par + (l_l * l_l - s_perp * s_perp).sqrt();
        let expected_p1_x = expected_s1 * ca;
        let expected_p1_y = expected_s1 * sa;

        let p1 = find_occurrence(&evaluated.document, "radial_mini/piston#2");
        assert!(
            (p1.x - expected_p1_x).abs() < 1e-4 && (p1.y - expected_p1_y).abs() < 1e-4,
            "at {crank_deg}°: piston 1 expected ({expected_p1_x:.4}, {expected_p1_y:.4}), got ({:.4}, {:.4})",
            p1.x,
            p1.y
        );

        // Fastened spinner follows crankshaft spin and flange Z = 25.0.
        let sp = find_occurrence(&evaluated.document, "radial_mini/spinner#1");
        assert!((sp.z - 25.0).abs() < 1e-4);
        assert!((sp.spin - crank_deg).abs() < 1e-4);
    }
}

#[test]
fn showcase_radial_5_aircraft_engine_evaluates_cleanly_with_declarative_kinematics() {
    let source = include_str!("../../../examples/showcase/radial_5_aircraft_engine.rs");
    assert!(
        !source.contains(".bind("),
        "radial_5_aircraft_engine.rs must contain zero string `.bind(...)` calls"
    );
    assert!(
        !source.contains("radial5/"),
        "radial_5_aircraft_engine.rs must contain zero hardcoded `radial5/...#n` paths"
    );

    let evaluated = eval_rust_dsl(source).expect("eval radial_5_aircraft_engine.rs");
    assert_eq!(evaluated.parts.len(), 109, "expected 109 part definitions");
    let occ_count = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == cadio_model::commands::OCCURRENCE)
        .count();
    let leaves = Assembly::try_leaves(&evaluated.assemblies).expect("placed parts");
    assert_eq!(leaves.len(), 619, "expected 619 assembly occurrences");
    assert_eq!(occ_count, leaves.len() + 2, "two local cylinder head tools");
    let driven_bindings: Vec<_> = evaluated
        .document
        .bindings
        .iter()
        .filter(|(k, _)| k.contains(".kind."))
        .collect();
    assert_eq!(
        driven_bindings.len(),
        33,
        "expected 33 live driven bindings (crank_drive + cam_idler_drive + cam_ring_drive + 10 valves + 10 rockers + 10 pushrods), got {driven_bindings:?}"
    );

    // Verify closed-loop kinematics, 1:4 counter-rotating 2-lobe cam ring, 1:1 cam idler, and
    // physically phase-locked 4-stroke piston-vs-valve timing across all 5 cylinders (0-3-1-4-2).
    let eval_at = |deg: f64| {
        let mut overrides = BTreeMap::new();
        overrides.insert("crank_deg".to_owned(), deg);
        eval_rust_dsl_with_overrides(source, &overrides)
            .unwrap_or_else(|e| panic!("radial5 eval failed at {deg}°: {e}"))
    };
    let ang_err = |actual: f64, expected: f64| {
        ((actual.rem_euclid(360.0) - expected.rem_euclid(360.0) + 180.0).rem_euclid(360.0) - 180.0)
            .abs()
    };
    let (r, l_m) = (13.0_f64, 64.0_f64);
    for crank_deg in [0.0_f64, 72.0, 144.0, 216.0, 288.0, 450.0, 594.0] {
        let swept = eval_at(crank_deg);
        let (cx, cy) = (
            -r * crank_deg.to_radians().sin(),
            r * crank_deg.to_radians().cos(),
        );
        let expected_p0_y = cy + (l_m * l_m - cx * cx).sqrt();
        let p0 = find_occurrence(&swept.document, "radial5/piston_skirt#1");
        assert!(
            p0.x.abs() < 1e-4 && (p0.y - expected_p0_y).abs() < 1e-4,
            "at {crank_deg}°: piston_skirt#1 expected (0, {expected_p0_y:.4}), got ({:.4}, {:.4})",
            p0.x,
            p0.y
        );
        assert!((find_occurrence(&swept.document, "radial5/prop_spinner#1").z - 59.4).abs() < 1e-4);
        assert!(
            ang_err(
                find_occurrence(&swept.document, "radial5/cam_lobe_intake#1").spin,
                -crank_deg / 4.0
            ) < 1e-4
        );
        assert!(
            ang_err(
                find_occurrence(&swept.document, "radial5/cam_idler_gear#1").spin,
                -crank_deg
            ) < 1e-4
        );
    }

    // All 5 cylinders: piston at TDC (>76 mm) with both valves closed at firing TDC; EX peaks
    // +270° after firing TDC and IN peaks +450° after firing TDC (1.4 mm lift, 0.0 mm opposite).
    for i in 0..5usize {
        let firing_tdc = (((i * 2) % 5) as f64) * 144.0;
        let (ux, uy) = (72.0 * (i as f64)).to_radians().sin_cos();
        let proj = |doc: &cadio_model::Document, id: &str| {
            let o = find_occurrence(doc, id);
            o.x * ux + o.y * uy
        };
        let (p_id, in_id, ex_id) = (
            format!("radial5/piston_skirt#{}", i + 1),
            format!("radial5/tappet_roller#{}", 2 * i + 1),
            format!("radial5/tappet_roller#{}", 2 * i + 2),
        );
        let at_tdc = eval_at(firing_tdc);
        assert!(proj(&at_tdc.document, &p_id) > 76.0, "cyl {i} TDC piston");
        assert!(
            (proj(&at_tdc.document, &in_id) - 20.5).abs() < 1e-4
                && (proj(&at_tdc.document, &ex_id) - 20.5).abs() < 1e-4,
            "cyl {i} firing TDC valves must dwell"
        );
        let at_ex = eval_at((firing_tdc + 270.0).rem_euclid(720.0));
        assert!(
            (proj(&at_ex.document, &ex_id) - 21.9).abs() < 1e-4
                && (proj(&at_ex.document, &in_id) - 20.5).abs() < 1e-4,
            "cyl {i} EX peak"
        );
        let at_in = eval_at((firing_tdc + 450.0).rem_euclid(720.0));
        assert!(
            (proj(&at_in.document, &in_id) - 21.9).abs() < 1e-4
                && (proj(&at_in.document, &ex_id) - 20.5).abs() < 1e-4,
            "cyl {i} IN peak"
        );
    }
}

#[test]
fn showcase_v_twin_engine_4stroke_evaluates_cleanly_with_declarative_kinematics() {
    let source = include_str!("../../../examples/showcase/v_twin_engine_4stroke.rs");
    assert!(
        !source.contains(".bind("),
        "v_twin_engine_4stroke.rs must contain zero string `.bind(...)` calls"
    );
    assert!(
        !source.contains("hero_vtwin/"),
        "v_twin_engine_4stroke.rs must contain zero hardcoded `hero_vtwin/...#n` paths"
    );

    let evaluated = eval_rust_dsl(source).expect("eval v_twin_engine_4stroke.rs");
    assert_eq!(evaluated.parts.len(), 62, "expected 62 part definitions");
    let occ_count = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == cadio_model::commands::OCCURRENCE)
        .count();
    assert_eq!(occ_count, 236, "expected 236 total occurrences");
    let driven_bindings: Vec<_> = evaluated
        .document
        .bindings
        .iter()
        .filter(|(k, _)| k.contains(".kind."))
        .collect();
    assert_eq!(
        driven_bindings.len(),
        10,
        "expected 10 live driven bindings (crank_drive + cam_drive + 4 valves + 4 rockers), got {driven_bindings:?}"
    );

    // Verify closed-loop slider-crank & 1:2 camshaft kinematics across 4 crank angles.
    let r = 12.0_f64;
    let l = 44.0_f64;
    for crank_deg in [0.0_f64, 90.0, 180.0, 270.0] {
        let mut overrides = BTreeMap::new();
        overrides.insert("crank_deg".to_owned(), crank_deg);
        let swept = eval_rust_dsl_with_overrides(source, &overrides)
            .unwrap_or_else(|e| panic!("v_twin eval failed at {crank_deg}°: {e}"));

        // Right bank (+30° from +Y -> direction (0.5, sqrt(3)/2))
        let a_r = (crank_deg + 30.0).to_radians();
        let s_r = r * a_r.cos() + (l * l - r * r * a_r.sin() * a_r.sin()).sqrt();
        let expected_rx = 0.5 * s_r;
        let expected_ry = 0.75_f64.sqrt() * s_r;
        let p_r = find_occurrence(&swept.document, "hero_vtwin/piston_skirt#1");
        assert!(
            (p_r.x - expected_rx).abs() < 1e-3 && (p_r.y - expected_ry).abs() < 1e-3,
            "at {crank_deg}°: right piston expected ({expected_rx:.4}, {expected_ry:.4}), got ({:.4}, {:.4})",
            p_r.x,
            p_r.y
        );

        // Left bank (-30° from +Y -> direction (-0.5, sqrt(3)/2))
        let a_l = (crank_deg - 30.0).to_radians();
        let s_l = r * a_l.cos() + (l * l - r * r * a_l.sin() * a_l.sin()).sqrt();
        let expected_lx = -0.5 * s_l;
        let expected_ly = 0.75_f64.sqrt() * s_l;
        let p_l = find_occurrence(&swept.document, "hero_vtwin/piston_skirt#2");
        assert!(
            (p_l.x - expected_lx).abs() < 1e-3 && (p_l.y - expected_ly).abs() < 1e-3,
            "at {crank_deg}°: left piston expected ({expected_lx:.4}, {expected_ly:.4}), got ({:.4}, {:.4})",
            p_l.x,
            p_l.y
        );

        // 1:2 counter-rotating camshaft
        let cam = find_occurrence(&swept.document, "hero_vtwin/camshaft#1");
        let expected_cam = -0.5 * crank_deg;
        let diff = (cam.spin - expected_cam).rem_euclid(360.0);
        let wrap = diff.min(360.0 - diff);
        assert!(
            wrap < 1e-4,
            "at {crank_deg}°: camshaft spin expected {expected_cam}, got {}",
            cam.spin
        );
    }
}

#[test]
fn dsl_loop_parameter_propagation_emits_live_slider_bindings() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const crank_deg: f64 = 0.0;

const MAX_LIFT: f64 = 4.0;

fn valve_lift(phase_deg: f64) -> f64 {
    let s = 0.5 + 0.5 * (0.5 * crank_deg - phase_deg).to_radians().sin();
    MAX_LIFT * s * s
}

pub fn guide() -> Part {
    Part::new("guide").tube("body", 5.0.mm(), 3.0.mm(), 12.0.mm())
}

pub fn valve() -> Part {
    Part::new("valve").cylinder("stem", 2.0.mm(), 20.0.mm())
}

pub fn valvetrain() -> Assembly {
    Assembly::build("valvetrain", |asm| {
        for i in 0..5 {
            let phase = (i as f64) * 72.0;
            let lift = valve_lift(phase);
            let g = asm
                .place(guide, Placement::polar(30.0.mm(), phase.deg(), 0.0.mm()))
                .grounded();
            let v = asm.add(valve);
            asm.slider(format!("valve_{i}"), g.origin(), v.origin())
                .driven(lift);
        }
    })
}
"#;

    let eval0 = eval_rust_dsl(source).expect("eval valvetrain at 0 deg");
    let offset_bindings: Vec<_> = eval0
        .document
        .bindings
        .iter()
        .filter(|(k, _)| k.ends_with(".kind.offset"))
        .collect();
    assert_eq!(
        offset_bindings.len(),
        5,
        "expected 5 live slider bindings from loop, got {offset_bindings:?}"
    );
    for (k, expr) in &offset_bindings {
        assert!(
            expr.contains("crank_deg") && expr.contains("to_rad("),
            "binding `{k}` should reference crank_deg via to_rad: `{expr}`"
        );
    }

    let mut overrides = BTreeMap::new();
    overrides.insert("crank_deg".to_owned(), 180.0);
    let eval180 = eval_rust_dsl_with_overrides(source, &overrides).expect("eval at 180 deg");

    let mut moved_count = 0usize;
    for i in 1..=5 {
        let id = format!("valvetrain/valve#{i}");
        let v0 = find_occurrence(&eval0.document, &id);
        let v180 = find_occurrence(&eval180.document, &id);
        let expected0 = {
            let s = 0.5 + 0.5 * (-((i - 1) as f64) * 72.0).to_radians().sin();
            4.0 * s * s
        };
        let expected180 = {
            let s = 0.5 + 0.5 * (90.0 - ((i - 1) as f64) * 72.0).to_radians().sin();
            4.0 * s * s
        };
        assert!(
            (v0.z - expected0).abs() < 1e-4,
            "{id} at 0 deg: expected z={expected0:.4}, got {:.4}",
            v0.z
        );
        assert!(
            (v180.z - expected180).abs() < 1e-4,
            "{id} at 180 deg: expected z={expected180:.4}, got {:.4}",
            v180.z
        );
        if (v180.z - v0.z).abs() > 1e-3 {
            moved_count += 1;
        }
    }
    assert_eq!(
        moved_count, 5,
        "all 5 loop-driven valves must move between 0 and 180 deg"
    );
}

#[test]
fn rigid_sub_assembly_moves_all_leaves_with_single_joint_and_ergonomics() {
    // Native Rust API check for neg units, Placement shortcuts, SweepCurve::nurbs, origin, and rigid sub-assembly.
    let neg_len = -10.25.mm();
    let neg_ang = -90.0.deg();
    assert!((neg_len.millimetres() - (-10.25)).abs() < 1e-12);
    assert!((neg_ang.to_degrees() - (-90.0)).abs() < 1e-12);

    let p_polar = Placement::polar(20.0.mm(), 90.0.deg(), -5.0.mm());
    assert!(p_polar.offset()[0].abs() < 1e-9);
    assert!((p_polar.offset()[1] - 20.0).abs() < 1e-9);
    assert!((p_polar.offset()[2] - (-5.0)).abs() < 1e-9);

    let nurbs = SweepCurve::nurbs(2, [[0.0, 0.0, 0.0], [5.0, 5.0, 0.0], [10.0, 0.0, 0.0]]);
    match nurbs {
        SweepCurve::Nurbs {
            degree,
            control,
            weights,
            knots,
        } => {
            assert_eq!(degree, 2);
            assert_eq!(control.len(), 3);
            assert_eq!(weights, vec![1.0, 1.0, 1.0]);
            assert_eq!(knots, vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
        }
        other => panic!("expected Nurbs, got {other:?}"),
    }

    // Evaluator check for rigid sub-assembly moving rigidly under one revolute joint.
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 0.0..360.0)]
const theta: f64 = 90.0;

pub fn base() -> Part {
    Part::new("base").cylinder("body", 15.0.mm(), 6.0.mm())
}

pub fn hub() -> Part {
    Part::new("hub").cylinder("body", 6.0.mm(), 10.0.mm())
}

pub fn pin() -> Part {
    Part::new("pin").cylinder("body", 2.0.mm(), 8.0.mm())
}

pub fn pipe() -> Part {
    Part::new("pipe").sweep(
        "body",
        Profile::circle(1.5.mm()),
        SweepCurve::nurbs(2, vec![[0.0, 0.0, 0.0], [4.0, 4.0, 0.0], [8.0, 0.0, 0.0]]),
    )
}

fn rotor_unit() -> Assembly {
    Assembly::build("rotor_unit", |u| {
        u.place(hub, Placement::at_z(-2.5.mm()));
        u.place(pin, Placement::at_y(12.0.mm()));
        u.place(pipe, Placement::polar(10.0.mm(), 0.0.deg(), 5.0.mm()).turned(-90.0.deg()));
        u.anchor("axis", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z);
    })
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.add(base).grounded();
        let r = asm.place_assembly("rotor", rotor_unit(), Placement::origin());
        asm.revolute("drive", b.origin(), r.anchor("axis")).driven(theta);
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("eval rigid sub-assembly rig");
    let hub = find_occurrence(&evaluated.document, "rig/hub#1");
    let pin = find_occurrence(&evaluated.document, "rig/pin#1");
    let pipe = find_occurrence(&evaluated.document, "rig/pipe#1");

    // At theta = 90 deg CCW about +Z:
    // - hub stays at (0, 0, -2.5) with spin = 90
    assert!(hub.x.abs() < 1e-4 && hub.y.abs() < 1e-4 && (hub.z - (-2.5)).abs() < 1e-4);
    assert!((hub.spin - 90.0).abs() < 1e-4);
    // - pin (originally at (0, 12, 0)) rotates to (-12, 0, 0)
    assert!(
        (pin.x - (-12.0)).abs() < 1e-4 && pin.y.abs() < 1e-4 && pin.z.abs() < 1e-4,
        "pin expected (-12, 0, 0), got ({:.4}, {:.4}, {:.4})",
        pin.x,
        pin.y,
        pin.z
    );
    // - pipe (originally at (10, 0, 5), turned -90 deg) rotates to (0, 10, 5) with spin = 0
    assert!(
        pipe.x.abs() < 1e-4 && (pipe.y - 10.0).abs() < 1e-4 && (pipe.z - 5.0).abs() < 1e-4,
        "pipe expected (0, 10, 5), got ({:.4}, {:.4}, {:.4})",
        pipe.x,
        pipe.y,
        pipe.z
    );
}

#[test]
fn parameterized_inline_circle_sweep_binds_profile_coordinates() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 1.0..=10.0)]
pub const TUBE_R: f64 = 2.0;

pub fn tube() -> Part {
    Part::new("tube").sweep(
        "body",
        Profile::circle(TUBE_R.mm()),
        SweepCurve::nurbs(2, vec![[0.0, 0.0, 0.0], [5.0, 5.0, 0.0], [10.0, 0.0, 0.0]]),
    )
}
"#;

    let mut evaluated = eval_rust_dsl(source).expect("parameterized circle sweep must evaluate");
    assert!(
        evaluated
            .document
            .bindings
            .keys()
            .any(|k| k.ends_with(".source.params.points[0][0]")),
        "expected profile coordinate bindings, got: {:?}",
        evaluated.document.bindings
    );
    assert!(
        !evaluated
            .document
            .bindings
            .keys()
            .any(|k| k.ends_with(".source.params.radius")),
        "must not emit nonexistent source.params.radius binding"
    );

    evaluated
        .document
        .parameters
        .insert("TUBE_R".to_owned(), "4.0".to_owned());
    let resolved = evaluated
        .document
        .resolve_bindings()
        .expect("resolve_bindings after changing TUBE_R");
    let p0x = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".source.params.points[0][0]"))
        .map(|(_, v)| *v)
        .expect("points[0][0] resolved");
    let p2x = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".source.params.points[2][0]"))
        .map(|(_, v)| *v)
        .expect("points[2][0] resolved");
    let a0x = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".source.params.arcs[0].through[0]"))
        .map(|(_, v)| *v)
        .expect("arcs[0].through[0] resolved");
    assert!((p0x - 4.0).abs() < 1e-6);
    assert!((p2x - (-4.0)).abs() < 1e-6);
    assert!((a0x - 4.0 * std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-6);
}

#[test]
fn named_mechanical_anchors_preserve_parameter_bindings_in_mates() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 10.0..=50.0)]
pub const PIN_Y: f64 = 20.0;

#[param(range = 0.0..=1.0)]
pub const TILT: f64 = 0.2;

pub fn base() -> Part {
    Part::new("base")
        .cylinder("body", 10.0.mm(), 5.0.mm())
        .anchor("pin", [0.0.mm(), PIN_Y.mm(), 0.0.mm()], [0.0, TILT, 1.0])
}

pub fn arm() -> Part {
    Part::new("arm")
        .box_("bar", 6.0.mm(), 30.0.mm(), 2.0.mm(), 2.0.mm())
        .anchor("hole", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.add(base).grounded();
        let a = asm.add(arm);
        asm.revolute("j_pin", b.anchor("pin"), a.anchor("hole")).free();
    })
}
"#;

    let mut evaluated = eval_rust_dsl(source).expect("parameterized anchor rig must evaluate");
    assert!(
        evaluated
            .document
            .bindings
            .keys()
            .any(|k| k.ends_with(".parent.origin[1]")),
        "expected parent.origin[1] binding, got: {:?}",
        evaluated.document.bindings
    );
    assert!(
        evaluated
            .document
            .bindings
            .keys()
            .any(|k| k.ends_with(".parent.normal[1]")),
        "expected parent.normal[1] binding, got: {:?}",
        evaluated.document.bindings
    );

    evaluated
        .document
        .parameters
        .insert("PIN_Y".to_owned(), "35.0".to_owned());
    evaluated
        .document
        .parameters
        .insert("TILT".to_owned(), "0.5".to_owned());
    let resolved = evaluated
        .document
        .resolve_bindings()
        .expect("resolve_bindings after updating PIN_Y and TILT");
    let origin_y = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".parent.origin[1]"))
        .map(|(_, v)| *v)
        .expect("parent.origin[1] resolved");
    let normal_y = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".parent.normal[1]"))
        .map(|(_, v)| *v)
        .expect("parent.normal[1] resolved");
    assert!((origin_y - 35.0).abs() < 1e-6);
    assert!((normal_y - (0.5 / (1.25_f64).sqrt())).abs() < 1e-6);
}

#[test]
fn early_return_inside_part_and_assembly_builder_closures_is_isolated() {
    let source = r#"
use cadio_design::prelude::*;

pub const INCLUDE_EXTRA: f64 = 0.0;

pub fn block() -> Part {
    Part::build("block", |p| {
        p.box_("base", 20.0.mm(), 20.0.mm(), 2.0.mm(), 10.0.mm());
        if INCLUDE_EXTRA < 0.5 {
            return;
        }
        p.cylinder("boss", 4.0.mm(), 15.0.mm());
    })
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let _b = asm.add(block).grounded();
        if INCLUDE_EXTRA < 0.5 {
            return;
        }
        asm.place(block, Placement::at_x(40.0.mm()));
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("early return inside builder closures must work");
    let block_part = evaluated
        .parts
        .iter()
        .find(|p| p.name() == "block")
        .expect("block part present");
    assert_eq!(
        block_part.features().len(),
        1,
        "early return must skip boss feature"
    );
    let occ_records: Vec<_> = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == "doc.occurrence")
        .collect();
    assert_eq!(
        occ_records.len(),
        1,
        "early return must skip second occurrence"
    );
}

#[test]
fn part_builder_delegated_methods_accept_typed_lengths() {
    let source = r#"
use cadio_design::prelude::*;

pub fn bracket() -> Part {
    Part::build("bracket", |p| {
        let body = p.box_("base", 20.0.mm(), 20.0.mm(), 2.0.mm(), 10.0.mm());
        let beveled = p.chamfer("bevel", &body, [0], 1.0.mm());
        let _rounded = p.fillet_edges("round", &beveled, [1], 0.5.mm());
        p.datum_plane("mid", "xy", 5.0.mm());
    })
}
"#;

    let evaluated =
        eval_rust_dsl(source).expect("typed lengths on PartBuilder methods must evaluate");
    let part = evaluated
        .parts
        .iter()
        .find(|p| p.name() == "bracket")
        .expect("bracket part present");
    assert_eq!(part.features().len(), 4);
}

#[test]
fn mounting_sub_assembly_preserves_grounded_mate_child_and_driven_closed_loop() {
    let source = r#"
use cadio_design::prelude::*;

pub fn link_a() -> Part {
    Part::new("link_a")
        .box_("body", 10.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
        .anchor("p0", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
        .anchor("p1", [10.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
}

pub fn link_b() -> Part {
    Part::new("link_b")
        .box_("body", 10.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
        .anchor("p0", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
        .anchor("p1", [10.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
}

pub fn link_c() -> Part {
    Part::new("link_c")
        .box_("body", 10.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
        .anchor("p0", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
        .anchor("p1", [10.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
}

fn grounded_child_sub() -> Assembly {
    Assembly::build("sub_grounded", |u| {
        let a = u.place(link_a, Placement::origin());
        // Ground the mate child at x = 25 so the parent must move to meet it, not vice versa.
        let b = u.place(link_b, Placement::at_x(25.0.mm())).grounded();
        u.fastened("a_to_b", a.anchor("p1"), b.anchor("p0"));
    })
}

fn driven_loop_sub() -> Assembly {
    Assembly::build("sub_loop", |u| {
        let a = u.place(link_a, Placement::origin()).grounded();
        let b = u.place(link_b, Placement::at_x(10.0.mm()));
        let c = u.place(link_c, Placement::at(5.0.mm(), 5.0.mm(), 0.0.mm()));
        u.revolute("j_ab", a.anchor("p1"), b.anchor("p0")).driven(120.0);
        u.revolute("j_bc", b.anchor("p1"), c.anchor("p0")).driven(120.0);
        u.revolute("j_ca", c.anchor("p1"), a.anchor("p0")).driven(120.0);
    })
}

pub fn top() -> Assembly {
    Assembly::build("top", |asm| {
        asm.place_assembly("g", grounded_child_sub(), Placement::origin());
        asm.place_assembly("l", driven_loop_sub(), Placement::at_y(40.0.mm()));
    })
}
"#;

    let evaluated = eval_rust_dsl(source)
        .expect("mounting grounded child and all-driven closed loop must succeed");
    // In `grounded_child_sub`, `link_b#1` was grounded at x=25, so `link_b#1` stays at x=25
    // and `link_a#1` moves to x=15 so `link_a.p1` (+10) meets `link_b.p0` (25).
    let b1 = find_occurrence(&evaluated.document, "top/link_b#1");
    let a1 = find_occurrence(&evaluated.document, "top/link_a#1");
    assert!(
        (b1.x - 25.0).abs() < 1e-4 && b1.y.abs() < 1e-4,
        "grounded child link_b#1 should stay at (25, 0), got ({:.4}, {:.4})",
        b1.x,
        b1.y
    );
    assert!(
        (a1.x - 15.0).abs() < 1e-4 && a1.y.abs() < 1e-4,
        "parent link_a#1 should move to (15, 0), got ({:.4}, {:.4})",
        a1.x,
        a1.y
    );
    assert!(
        b1.grounded,
        "emitted document occurrence must persist explicit grounded flag"
    );
    assert!(
        !a1.grounded,
        "non-grounded parent occurrence must not be marked grounded"
    );
}

#[test]
fn evaluator_dispatches_pattern_circular_full_builder_method() {
    let source = r#"
use cadio_design::prelude::*;

pub fn bolt() -> Part {
    Part::new("bolt").cylinder("body", 2.0.mm(), 8.0.mm())
}

pub fn flange() -> Assembly {
    Assembly::build("flange", |asm| {
        let _bolts = asm.pattern_circular_full(
            bolt,
            Placement::at_x(20.0.mm()),
            [0.0.mm(), 0.0.mm(), 0.0.mm()],
            Axis::Z,
            4,
            180.0,
            1,
        );
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("pattern_circular_full must evaluate in DSL");
    let occs: Vec<_> = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == cadio_model::commands::OCCURRENCE)
        .collect();
    assert_eq!(occs.len(), 4);
}

#[test]
fn parameterized_anchor_axis_rotating_onto_x_switches_ref_basis_without_div_zero() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 0.0..=1.0)]
pub const T: f64 = 0.0;

pub fn base() -> Part {
    Part::new("base")
        .cylinder("body", 10.0.mm(), 5.0.mm())
        .anchor("pin", [0.0.mm(), 0.0.mm(), 0.0.mm()], [T, 0.0, 1.0 - T])
}

pub fn arm() -> Part {
    Part::new("arm")
        .box_("bar", 6.0.mm(), 20.0.mm(), 2.0.mm(), 2.0.mm())
        .anchor("hole", [0.0.mm(), 0.0.mm(), 0.0.mm()], Axis::Z)
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let b = asm.add(base).grounded();
        let a = asm.add(arm);
        asm.revolute("j_pin", b.anchor("pin"), a.anchor("hole")).free();
    })
}
"#;

    let mut evaluated = eval_rust_dsl(source).expect("initial T=0 eval must succeed");
    // Rotating the normal from [0, 0, 1] onto [1, 0, 0] must switch ref_axis cleanly to [0, 1, 0]
    // without dividing by zero.
    evaluated
        .document
        .parameters
        .insert("T".to_owned(), "1.0".to_owned());
    let resolved = evaluated
        .document
        .resolve_bindings()
        .expect("resolve_bindings at T=1.0 must succeed without div-by-zero");
    let rx = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".parent.ref_axis[0]"))
        .map(|(_, v)| *v)
        .expect("ref_axis[0]");
    let ry = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".parent.ref_axis[1]"))
        .map(|(_, v)| *v)
        .expect("ref_axis[1]");
    let rz = resolved
        .iter()
        .find(|(k, _)| k.ends_with(".parent.ref_axis[2]"))
        .map(|(_, v)| *v)
        .expect("ref_axis[2]");
    assert!(
        rx.abs() < 1e-6 && (ry - 1.0).abs() < 1e-6 && rz.abs() < 1e-6,
        "expected ref_axis [0, 1, 0] when normal=[1, 0, 0], got [{rx}, {ry}, {rz}]"
    );
}

#[test]
fn grounded_standalone_part_does_not_prevent_solving_disconnected_mated_component() {
    let source = r#"
use cadio_design::prelude::*;

pub fn base() -> Part {
    Part::new("base").box_("body", 20.0.mm(), 20.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn rail() -> Part {
    Part::new("rail").box_("body", 10.0.mm(), 10.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn carriage() -> Part {
    Part::new("carriage").box_("body", 6.0.mm(), 6.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let _standalone = asm.place(base, Placement::at_x(-40.0.mm())).grounded();
        let r = asm.place(rail, Placement::at_x(10.0.mm()));
        let c = asm.add(carriage);
        asm.slider("slide", r.origin(), c.origin()).driven(15.0);
    })
}
"#;

    let evaluated = eval_rust_dsl(source)
        .expect("disconnected mated component must solve alongside grounded base");
    let rail = find_occurrence(&evaluated.document, "rig/rail#1");
    let carriage = find_occurrence(&evaluated.document, "rig/carriage#1");
    assert!((rail.x - 10.0).abs() < 1e-4 && rail.z.abs() < 1e-4);
    assert!(
        (carriage.x - 10.0).abs() < 1e-4 && (carriage.z - 15.0).abs() < 1e-4,
        "carriage expected at (10, 0, 15), got ({:.4}, {:.4}, {:.4})",
        carriage.x,
        carriage.y,
        carriage.z
    );
}

#[test]
fn inline_part_values_placed_in_assembly_register_definitions_and_deduplicate() {
    let source = r#"
use cadio_design::prelude::*;

fn make_pin() -> Part {
    Part::new("pin").cylinder("body", 2.0.mm(), 10.0.mm())
}

pub fn jig() -> Assembly {
    Assembly::build("jig", |asm| {
        asm.add(make_pin()).grounded();
        asm.place(make_pin(), Placement::at_x(20.0.mm()));
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("inline Part placements must register definition");
    assert_eq!(
        evaluated.parts.len(),
        1,
        "identical inline Part values must deduplicate to one definition"
    );
    assert_eq!(evaluated.parts[0].name(), "pin");
    assert!(
        evaluated
            .document
            .program
            .iter()
            .any(|r| r.id == "pin/body" || r.id == "body"),
        "emitted document must include the inline Part's feature record"
    );
}

#[test]
fn assembly_builder_fit_accepts_instance_ref_handles() {
    let source = r#"
use cadio_design::prelude::*;

pub fn shaft() -> Part {
    Part::new("shaft").cylinder("body", 5.0.mm(), 20.0.mm())
}

pub fn bore() -> Part {
    Part::new("bore").tube("body", 10.0.mm(), 5.05.mm(), 20.0.mm())
}

pub fn joint() -> Assembly {
    Assembly::build("joint", |asm| {
        let s = asm.add(shaft).grounded();
        let b = asm.add(bore);
        asm.fit(&s, &b, 0.05.mm(), 0.02.mm());
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("asm.fit(&s, &b, ...) must evaluate in DSL");
    let fit_count = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == cadio_model::commands::FIT)
        .count();
    assert_eq!(fit_count, 1);
}

#[test]
fn nested_part_and_assembly_builder_refs_dispatch_to_originating_builder() {
    let source = r#"
use cadio_design::prelude::*;

pub fn outer_part() -> Part {
    Part::build("outer_part", |outer| {
        let _inner = Part::build("inner_part", |_inner| {
            outer.cylinder("from_inner_closure", 4.0.mm(), 10.0.mm());
        });
    })
}

pub fn outer_asm() -> Assembly {
    Assembly::build("outer_asm", |outer| {
        let _sub = Assembly::build("inner_asm", |_inner| {
            outer.add(outer_part).grounded();
        });
    })
}
"#;

    let evaluated = eval_rust_dsl(source).expect("nested builder closures must dispatch to owner");
    let outer_part = evaluated
        .parts
        .iter()
        .find(|p| p.name() == "outer_part")
        .expect("outer_part present");
    assert_eq!(
        outer_part.features().len(),
        1,
        "feature added to outer builder from nested closure must belong to outer_part"
    );
    let occs: Vec<_> = evaluated
        .document
        .program
        .iter()
        .filter(|r| r.command == cadio_model::commands::OCCURRENCE)
        .collect();
    assert_eq!(
        occs.len(),
        1,
        "occurrence added to outer assembly builder from nested closure must belong to outer_asm"
    );
}

#[test]
fn inline_parts_with_equal_initial_values_but_different_param_bindings_conflict() {
    let source = r#"
use cadio_design::prelude::*;

#[param(range = 1.0..=20.0)]
pub const A: f64 = 5.0;

#[param(range = 1.0..=20.0)]
pub const B: f64 = 5.0;

fn make_pin(r: f64) -> Part {
    Part::new("pin").cylinder("body", r.mm(), 10.0.mm())
}

pub fn jig() -> Assembly {
    Assembly::build("jig", |asm| {
        asm.add(make_pin(A)).grounded();
        asm.place(make_pin(B), Placement::at_x(20.0.mm()));
    })
}
"#;

    let err = eval_rust_dsl(source)
        .expect_err("same-named inline parts bound to different params must be rejected");
    assert!(
        err.message.contains("conflicting inline part definition"),
        "unexpected error: {err}"
    );

    let material_conflict = r#"
use cadio_design::prelude::*;

fn make_pin_alum() -> Part {
    Part::new("pin")
        .cylinder("body", 5.0.mm(), 10.0.mm())
        .material(Material::Aluminum)
}

fn make_pin_iron() -> Part {
    Part::new("pin")
        .cylinder("body", 5.0.mm(), 10.0.mm())
        .material(Material::CastIron)
}

pub fn jig() -> Assembly {
    Assembly::build("jig", |asm| {
        asm.add(make_pin_alum()).grounded();
        asm.place(make_pin_iron(), Placement::at_x(20.0.mm()));
    })
}
"#;
    let mat_err = eval_rust_dsl(material_conflict)
        .expect_err("same-named inline parts with different materials must be rejected");
    assert!(
        mat_err
            .message
            .contains("conflicting inline part definition"),
        "unexpected error: {mat_err}"
    );
}

#[test]
fn free_revolute_joint_with_grounded_child_propagates_parent_to_child() {
    let source = r#"
use cadio_design::prelude::*;

pub fn arm() -> Part {
    Part::new("arm").box_("body", 10.0.mm(), 4.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn post() -> Part {
    Part::new("post").cylinder("body", 4.0.mm(), 10.0.mm())
}

pub fn rig() -> Assembly {
    Assembly::build("rig", |asm| {
        let a = asm.place(arm, Placement::origin());
        let p = asm.place(post, Placement::at_z(10.0.mm())).grounded();
        asm.revolute("j_free", a.origin(), p.origin()).free();
    })
}
"#;

    let evaluated = eval_rust_dsl(source)
        .expect("free revolute with grounded child must propagate parent to child");
    let arm = find_occurrence(&evaluated.document, "rig/arm#1");
    let post = find_occurrence(&evaluated.document, "rig/post#1");
    assert!((post.z - 10.0).abs() < 1e-4);
    assert!(
        (arm.z - 10.0).abs() < 1e-4,
        "parent arm expected at z=10 to meet grounded child, got z={:.4}",
        arm.z
    );

    // Distance mate with grounded child must negate signed distance when solving parent.
    let dist_source = r#"
use cadio_design::prelude::*;

pub fn plate() -> Part {
    Part::new("plate").box_("body", 10.0.mm(), 10.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn cap() -> Part {
    Part::new("cap").box_("body", 10.0.mm(), 10.0.mm(), 2.0.mm(), 2.0.mm())
}

pub fn stack() -> Assembly {
    Assembly::build("stack", |asm| {
        let p = asm.place(plate, Placement::origin());
        let c = asm.place(cap, Placement::at_z(10.0.mm())).grounded();
        asm.mate("gap", p.origin(), c.origin(), MateKind::Distance { value: 5.0 });
    })
}
"#;
    let dist_eval = eval_rust_dsl(dist_source)
        .expect("distance mate with grounded child must invert distance sign for parent");
    let plate = find_occurrence(&dist_eval.document, "stack/plate#1");
    let cap = find_occurrence(&dist_eval.document, "stack/cap#1");
    assert!((cap.z - 10.0).abs() < 1e-4);
    assert!(
        (plate.z - 5.0).abs() < 1e-4,
        "parent plate expected at z=5 (10 - 5), got z={:.4}",
        plate.z
    );
}

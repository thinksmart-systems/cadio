//! Wave 2B Track 2B-3 Rust DSL evaluation and `lift_document` round-trip tests:
//! - `doc.sweep` with structured `twist_law` and `scale_law` lifts with zero unlifted records
//!   and re-evaluates to bit-identical mass properties.
//! - `doc.fillet_face_to_face` and `doc.fillet_vertex_setback` (uniform + per-edge) round-trip
//!   cleanly through `Part` -> `Document` -> `lift_document` -> `eval_rust_dsl`.

use std::f64::consts::PI;

use cadio_design::{
    Part, Plane, Sketch, SweepCurve, SweepLaw, SweepOptions, VertexEdgeSetbackParam, eval_rust_dsl,
    lift_document,
};
use cadio_kernel::mass::volume;
use cadio_kernel::validate::validate;
use cadio_model::Unit;

#[test]
fn wave2b_sweep_laws_roundtrip_through_cadio_and_lift_document() {
    let part = Part::new("twisted_taper")
        .sketch(
            "profile",
            Sketch::on(Plane::XY)
                .closed_loop([[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "blade",
            "profile",
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [0.0, 0.0, 40.0],
            },
            SweepOptions::new()
                .twist_law(SweepLaw::smooth_step(0.0, PI / 2.0))
                .scale_law(SweepLaw::piecewise_linear(vec![
                    (0.0, 1.0),
                    (0.5, 1.25),
                    (1.0, 0.75),
                ])),
        );

    let orig_body = part.body().expect("original law sweep builds");
    validate(&orig_body).expect("original law sweep validates");
    let orig_vol = volume(&orig_body);

    // Serialize -> parse `.cadio` text -> lift to Rust DSL -> re-evaluate -> compare bit-identically.
    let doc = part.program(Unit::Millimetre);
    let cadio_text = doc.to_text();
    let parsed = cadio_model::Document::parse(&cadio_text).expect("parse .cadio text");
    let lifted = lift_document(&parsed);
    assert!(
        lifted.is_complete(),
        "expected zero unlifted records, got: {:?}\nsource:\n{}",
        lifted.unlifted,
        lifted.source
    );
    assert!(lifted.source.contains("SweepLaw::SmoothStep"));
    assert!(lifted.source.contains("SweepLaw::PiecewiseLinear"));

    let reevaluated = eval_rust_dsl(&lifted.source).expect("lifted DSL re-evaluates");
    assert_eq!(reevaluated.parts.len(), 1);
    let lifted_body = reevaluated.parts[0]
        .body()
        .expect("lifted law sweep builds");
    validate(&lifted_body).expect("lifted law sweep validates");
    assert_eq!(
        volume(&lifted_body).to_bits(),
        orig_vol.to_bits(),
        "lifted sweep volume must be bit-identical to original"
    );
    assert_eq!(lifted_body.face_count(), orig_body.face_count());
}

#[test]
fn wave2b_face_to_face_and_vertex_setback_lift_roundtrip() {
    // 1. Face-to-face blend round-trip on a box (faces 0 and 2 are adjacent bottom/side planes).
    let f2f_part = Part::new("f2f_demo")
        .box_("b", 20.0, 20.0, 10.0, 10.0)
        .fillet_face_to_face("blend", "b", 1, 2, 2.5);
    let f2f_body = f2f_part.body().expect("face-to-face DSL part builds");
    validate(&f2f_body).expect("face-to-face body validates");
    let f2f_vol = volume(&f2f_body);

    let f2f_doc = cadio_model::Document::parse(&f2f_part.program(Unit::Millimetre).to_text())
        .expect("parse f2f .cadio");
    let f2f_lifted = lift_document(&f2f_doc);
    assert!(
        f2f_lifted.is_complete(),
        "f2f lift unlifted: {:?}",
        f2f_lifted.unlifted
    );
    assert!(f2f_lifted.source.contains(".fillet_face_to_face("));
    let f2f_re = eval_rust_dsl(&f2f_lifted.source).expect("f2f lifted DSL evals");
    let f2f_re_body = f2f_re.parts[0].body().expect("f2f lifted body builds");
    assert_eq!(volume(&f2f_re_body).to_bits(), f2f_vol.to_bits());

    // 2. Uniform vertex setback round-trip.
    let vs_part = Part::new("vs_demo")
        .box_("b", 20.0, 20.0, 10.0, 10.0)
        .fillet_vertex_setback("corner", "b", 0, 1.5, 3.0);
    let vs_body = vs_part.body().expect("vertex setback DSL part builds");
    validate(&vs_body).expect("vertex setback body validates");
    let vs_vol = volume(&vs_body);

    let vs_doc = cadio_model::Document::parse(&vs_part.program(Unit::Millimetre).to_text())
        .expect("parse vs .cadio");
    let vs_lifted = lift_document(&vs_doc);
    assert!(
        vs_lifted.is_complete(),
        "vs lift unlifted: {:?}",
        vs_lifted.unlifted
    );
    assert!(vs_lifted.source.contains(".fillet_vertex_setback("));
    let vs_re = eval_rust_dsl(&vs_lifted.source).expect("vs lifted DSL evals");
    let vs_re_body = vs_re.parts[0].body().expect("vs lifted body builds");
    assert_eq!(volume(&vs_re_body).to_bits(), vs_vol.to_bits());

    // 3. Per-edge asymmetric vertex setback round-trip.
    let base_box = Part::new("base")
        .box_("b", 20.0, 20.0, 10.0, 10.0)
        .body()
        .expect("base box");
    let v0 = base_box.vertices[0].id;
    let inc: Vec<u64> = base_box
        .edges
        .iter()
        .enumerate()
        .filter(|(_, e)| e.vertices.contains(&v0))
        .map(|(idx, _)| idx as u64)
        .collect();
    assert_eq!(inc.len(), 3);

    let asym_part = Part::new("vs_asym")
        .box_("b", 20.0, 20.0, 10.0, 10.0)
        .fillet_vertex_setback_per_edge(
            "corner",
            "b",
            0,
            [
                VertexEdgeSetbackParam {
                    edge: inc[0],
                    radius: 1.0,
                    setback: 2.5,
                },
                VertexEdgeSetbackParam {
                    edge: inc[1],
                    radius: 1.0,
                    setback: 3.5,
                },
                VertexEdgeSetbackParam {
                    edge: inc[2],
                    radius: 1.0,
                    setback: 4.5,
                },
            ],
        );
    let asym_body = asym_part.body().expect("asymmetric setback builds");
    validate(&asym_body).expect("asymmetric setback validates");
    let asym_vol = volume(&asym_body);

    let asym_doc = cadio_model::Document::parse(&asym_part.program(Unit::Millimetre).to_text())
        .expect("parse asym .cadio");
    let asym_lifted = lift_document(&asym_doc);
    assert!(
        asym_lifted.is_complete(),
        "asym lift unlifted: {:?}",
        asym_lifted.unlifted
    );
    assert!(
        asym_lifted
            .source
            .contains(".fillet_vertex_setback_per_edge(")
    );
    let asym_re = eval_rust_dsl(&asym_lifted.source).expect("asym lifted DSL evals");
    let asym_re_body = asym_re.parts[0].body().expect("asym lifted body builds");
    assert_eq!(volume(&asym_re_body).to_bits(), asym_vol.to_bits());
}

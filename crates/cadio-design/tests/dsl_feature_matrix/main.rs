//! Systematic feature matrix for `cadio-design` DSL primitives, operations,
//! compositions, datums, rules, units, intervals, and SKU configurations.
//!
//! Every built solid is verified against:
//! - kernel B-Rep topological validation (`cadio_kernel::validate::validate`),
//! - complete coedge pcurves across every shell/face/loop,
//! - closed watertight tessellation (`is_closed == true`),
//! - analytical closed-form volume, surface area, centroid, and bounding box.
#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use cadio_design::part::{ExtrudeToLimitOptions, LoftOptions};
use cadio_design::rules::check_with_assembly;
use cadio_design::{
    Assembly, Checked, Circle, Context, Interval, Length, LoftSection, Manifest, MateKind,
    Millimetre, Part, Placement, Plane, Profile, ReplaceSurface, Rule, Sketch, Status, SweepCurve,
    SweepOptions, TopologyAnchor, centimetres, emit_with_assemblies, eval_rust_dsl,
    evaluate_configurations, export_configurations, inches, lift_document, metres, mm, rule, rules,
};
use cadio_kernel::mass::{area, centroid, volume};
use cadio_kernel::spatial::Aabb3;
use cadio_kernel::validate::validate;
use cadio_kernel::{is_closed, tessellate};
use cadio_model::commands::{Command, LimitKind, OverflowMode, ReplaceFaceParams};
use cadio_model::{Body, Point3, Sense, SurfaceDef, Unit, Vector3};

fn assert_complete_pcurves(body: &Body, label: &str) {
    for shell in &body.shells {
        for face in &shell.faces {
            for loop_ in &face.loops {
                for coedge in &loop_.coedges {
                    assert!(
                        coedge.pcurve.is_some(),
                        "{label}: face {} coedge {:?} missing pcurve",
                        face.id.value(),
                        coedge.edge
                    );
                }
            }
        }
    }
}

fn mesh_aabb(body: &Body, label: &str) -> Aabb3 {
    let tris =
        tessellate(body, body.tolerance).unwrap_or_else(|e| panic!("{label}: tessellate: {e}"));
    assert!(is_closed(&tris), "{label}: mesh must be closed");
    assert!(!tris.is_empty(), "{label}: mesh must be non-empty");
    Aabb3::from_points(tris.iter().flat_map(|t| [t.a, t.b, t.c]))
        .unwrap_or_else(|| panic!("{label}: empty AABB"))
}

struct ExpectedMass {
    volume: f64,
    area: f64,
    centroid: [f64; 3],
    bbox_min: [f64; 3],
    bbox_max: [f64; 3],
    vol_tol: f64,
    area_tol: f64,
    pos_tol: f64,
}

fn verify_solid_analytical(body: &Body, label: &str, expected: ExpectedMass) {
    validate(body).unwrap_or_else(|e| panic!("{label}: validate failed: {e:?}"));
    assert_complete_pcurves(body, label);
    let aabb = mesh_aabb(body, label);

    let vol = volume(body);
    assert!(
        (vol - expected.volume).abs() <= expected.vol_tol,
        "{label}: volume {vol} != expected {} (tol {})",
        expected.volume,
        expected.vol_tol
    );

    let surf_area = area(body);
    assert!(
        (surf_area - expected.area).abs() <= expected.area_tol,
        "{label}: area {surf_area} != expected {} (tol {})",
        expected.area,
        expected.area_tol
    );

    let c = centroid(body).unwrap_or_else(|e| panic!("{label}: centroid failed: {e}"));
    let exp_c = Point3::new(
        expected.centroid[0],
        expected.centroid[1],
        expected.centroid[2],
    );
    assert!(
        c.distance(exp_c) <= expected.pos_tol,
        "{label}: centroid {c:?} != expected {exp_c:?}"
    );

    for (axis, (got_min, exp_min, got_max, exp_max)) in [
        (
            "x",
            (
                aabb.min.x,
                expected.bbox_min[0],
                aabb.max.x,
                expected.bbox_max[0],
            ),
        ),
        (
            "y",
            (
                aabb.min.y,
                expected.bbox_min[1],
                aabb.max.y,
                expected.bbox_max[1],
            ),
        ),
        (
            "z",
            (
                aabb.min.z,
                expected.bbox_min[2],
                aabb.max.z,
                expected.bbox_max[2],
            ),
        ),
    ] {
        assert!(
            (got_min - exp_min).abs() <= expected.pos_tol,
            "{label}: bbox {axis}_min {got_min} != {exp_min}"
        );
        assert!(
            (got_max - exp_max).abs() <= expected.pos_tol,
            "{label}: bbox {axis}_max {got_max} != {exp_max}"
        );
    }
}

mod core_features;
mod wave_matrix;

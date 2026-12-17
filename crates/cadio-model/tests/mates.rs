//! Behavioural tests for assembly mate schemas, validation, and deterministic tree solving.

#![allow(clippy::expect_used, reason = "test fixtures")]
use std::collections::BTreeMap;

use cadio_model::commands::{
    ASSEMBLY, MATE, MateParams, REMOVE_MATE, RemoveMateParams, SET_MATE_VALUE, SetMateValueParams,
    validate_record,
};
use cadio_model::{
    AssemblyMate, MateDofKind, MateError, MateKind, OccurrencePlacement, TopologyAnchor,
    anchor_world_frame, apply_mate_value, solve_mate_tree,
};
use serde_json::json;

fn anchor(
    entity: &str,
    origin: [f64; 3],
    normal: [f64; 3],
    ref_axis: [f64; 3],
    label: &str,
) -> TopologyAnchor {
    TopologyAnchor::new(entity, origin, normal, ref_axis, label)
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn norm(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

fn assert_vec_close(actual: [f64; 3], expected: [f64; 3], what: &str) {
    let diff = norm(sub(actual, expected));
    assert!(
        diff < 1e-6,
        "{what}: expected {expected:?}, got {actual:?} (diff {diff})"
    );
}

#[test]
fn all_nine_mate_kinds_align_world_frames_accurately() {
    let parent_occ = OccurrencePlacement {
        x: 15.0,
        y: -8.0,
        z: 4.0,
        spin: 30.0,
        tilt: 90.0, // hits gimbal lock to prove Euler extraction is exact
        roll: 0.0,
    };
    let child_base = OccurrencePlacement {
        x: -3.0,
        y: 7.0,
        z: 2.0,
        spin: 15.0,
        tilt: 20.0,
        roll: -25.0,
    };
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), parent_occ);
    base.insert("part".to_owned(), child_base);

    let p_anchor = anchor(
        "base",
        [2.0, 3.0, 5.0],
        [0.0, 1.0, 0.0],
        [0.0, 0.0, 1.0],
        "p_face",
    );
    let c_anchor = anchor(
        "part",
        [1.0, -2.0, 4.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        "c_face",
    );

    // 1. Coincident
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m1".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Coincident,
        }],
    )
    .expect("coincident");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    assert_vec_close(cw.origin, pw.origin, "coincident origin");
    assert_vec_close(cw.normal, pw.normal, "coincident normal");
    assert_eq!(solved.mates[0].dof, MateDofKind::Planar);

    // 2. Concentric
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m2".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Concentric,
        }],
    )
    .expect("concentric");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    assert_vec_close(cw.normal, pw.normal, "concentric axis");
    assert!(
        norm(cross(sub(cw.origin, pw.origin), pw.normal)) < 1e-6,
        "concentric origin lies on parent axis"
    );
    assert_eq!(solved.mates[0].dof, MateDofKind::Cylindrical);

    // 3. Parallel
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m3".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Parallel,
        }],
    )
    .expect("parallel");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    let c0w = anchor_world_frame(&c_anchor, child_base).unwrap();
    assert_vec_close(cw.normal, pw.normal, "parallel normal");
    assert_vec_close(cw.origin, c0w.origin, "parallel keeps anchor origin");
    assert_eq!(solved.mates[0].dof, MateDofKind::ParallelOrient);

    // 4. Perpendicular
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m4".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Perpendicular,
        }],
    )
    .expect("perpendicular");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    assert!(
        dot(cw.normal, pw.normal).abs() < 1e-6,
        "perpendicular normals dot=0, got {}",
        dot(cw.normal, pw.normal)
    );
    assert_eq!(solved.mates[0].dof, MateDofKind::ParallelOrient);

    // 5. Distance
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m5".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Distance { value: 12.5 },
        }],
    )
    .expect("distance");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    assert_vec_close(cw.normal, pw.normal, "distance normal");
    let expected_origin = [
        pw.origin[0] + 12.5 * pw.normal[0],
        pw.origin[1] + 12.5 * pw.normal[1],
        pw.origin[2] + 12.5 * pw.normal[2],
    ];
    assert_vec_close(cw.origin, expected_origin, "distance origin");
    assert_eq!(solved.mates[0].dof, MateDofKind::Planar);

    // 6. Angle
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m6".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Angle { degrees: 37.0 },
        }],
    )
    .expect("angle");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    let cos_angle = dot(cw.normal, pw.normal);
    assert!(
        (cos_angle - 37.0_f64.to_radians().cos()).abs() < 1e-6,
        "angle cos mismatch: {cos_angle}"
    );
    assert_eq!(solved.mates[0].dof, MateDofKind::ParallelOrient);

    // 7. Fastened with offset + angles
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m7".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Fastened {
                offset: [5.0, -2.0, 3.0],
                angles: [90.0, 0.0, 0.0],
            },
        }],
    )
    .expect("fastened");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    let expected_origin = [
        pw.origin[0] + 5.0 * pw.ref_axis[0] - 2.0 * pw.binormal[0] + 3.0 * pw.normal[0],
        pw.origin[1] + 5.0 * pw.ref_axis[1] - 2.0 * pw.binormal[1] + 3.0 * pw.normal[1],
        pw.origin[2] + 5.0 * pw.ref_axis[2] - 2.0 * pw.binormal[2] + 3.0 * pw.normal[2],
    ];
    assert_vec_close(cw.origin, expected_origin, "fastened offset origin");
    assert_vec_close(cw.normal, pw.normal, "fastened normal");
    assert_vec_close(cw.ref_axis, pw.binormal, "fastened +90 spin ref_axis");
    assert_eq!(solved.mates[0].dof, MateDofKind::Fixed);

    // 8. Revolute
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m8".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Revolute { angle: 60.0 },
        }],
    )
    .expect("revolute");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    assert_vec_close(cw.origin, pw.origin, "revolute origin");
    assert_vec_close(cw.normal, pw.normal, "revolute axis");
    let rad = 60.0_f64.to_radians();
    let expected_ref = [
        rad.cos() * pw.ref_axis[0] + rad.sin() * pw.binormal[0],
        rad.cos() * pw.ref_axis[1] + rad.sin() * pw.binormal[1],
        rad.cos() * pw.ref_axis[2] + rad.sin() * pw.binormal[2],
    ];
    assert_vec_close(cw.ref_axis, expected_ref, "revolute ref_axis");
    assert!(matches!(
        solved.mates[0].dof,
        MateDofKind::Revolute { angle, .. } if (angle - 60.0).abs() < 1e-9
    ));

    // 9. Slider
    let solved = solve_mate_tree(
        &base,
        &[AssemblyMate {
            id: "m9".to_owned(),
            parent: p_anchor.clone(),
            child: c_anchor.clone(),
            kind: MateKind::Slider { offset: -7.5 },
        }],
    )
    .expect("slider");
    let pw = anchor_world_frame(&p_anchor, solved.placements["base"]).unwrap();
    let cw = anchor_world_frame(&c_anchor, solved.placements["part"]).unwrap();
    let expected_origin = [
        pw.origin[0] - 7.5 * pw.normal[0],
        pw.origin[1] - 7.5 * pw.normal[1],
        pw.origin[2] - 7.5 * pw.normal[2],
    ];
    assert_vec_close(cw.origin, expected_origin, "slider origin");
    assert_vec_close(cw.normal, pw.normal, "slider axis");
    assert_vec_close(cw.ref_axis, pw.ref_axis, "slider ref_axis");
    assert!(matches!(
        solved.mates[0].dof,
        MateDofKind::Slider { offset, .. } if (offset + 7.5).abs() < 1e-9
    ));
}

#[test]
fn multi_level_chain_and_upstream_anchor_movement_re_solve_children() {
    let mut base = BTreeMap::new();
    base.insert("a".to_owned(), OccurrencePlacement::at_origin());
    base.insert("b".to_owned(), OccurrencePlacement::at_origin());
    base.insert("c".to_owned(), OccurrencePlacement::at_origin());

    let mates_v1 = vec![
        AssemblyMate {
            id: "ab".to_owned(),
            parent: anchor(
                "a",
                [10.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "top",
            ),
            child: anchor(
                "b",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bot",
            ),
            kind: MateKind::Revolute { angle: 90.0 },
        },
        AssemblyMate {
            id: "bc".to_owned(),
            parent: anchor(
                "b",
                [5.0, 0.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "tip",
            ),
            child: anchor(
                "c",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "pin",
            ),
            kind: MateKind::Slider { offset: 4.0 },
        },
    ];

    let solved_v1 = solve_mate_tree(&base, &mates_v1).expect("chain v1");
    assert_eq!(solved_v1.roots, vec!["a".to_owned()]);
    // B sits at (10, 0, 0) rotated 90 deg about Z, so B's local (5, 0, 2) maps to (10, 5, 2).
    // C slides +4 along Z, landing at (10, 5, 6).
    let c_v1 = solved_v1.placements["c"];
    assert_vec_close([c_v1.x, c_v1.y, c_v1.z], [10.0, 5.0, 6.0], "chain v1 C pos");

    // Upstream A's anchor origin shifts (e.g., parameter/dimension edit on part A).
    let mut mates_v2 = mates_v1;
    mates_v2[0].parent.origin = [25.0, -3.0, 1.0];
    let solved_v2 = solve_mate_tree(&base, &mates_v2).expect("chain v2");
    let c_v2 = solved_v2.placements["c"];
    assert_vec_close([c_v2.x, c_v2.y, c_v2.z], [25.0, 2.0, 7.0], "chain v2 C pos");

    // Determinism across repeated runs.
    let solved_v2_repeat = solve_mate_tree(&base, &mates_v2).expect("chain v2 repeat");
    assert_eq!(solved_v2, solved_v2_repeat);
}

#[test]
fn revolute_and_slider_single_joint_dof_sweep() {
    let mut base = BTreeMap::new();
    base.insert("base".to_owned(), OccurrencePlacement::at_origin());
    base.insert("arm".to_owned(), OccurrencePlacement::at_origin());
    base.insert("carriage".to_owned(), OccurrencePlacement::at_origin());

    let mut mates = vec![
        AssemblyMate {
            id: "joint_rev".to_owned(),
            parent: anchor(
                "base",
                [0.0, 0.0, 10.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "pivot",
            ),
            child: anchor(
                "arm",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "hub",
            ),
            kind: MateKind::Revolute { angle: 0.0 },
        },
        AssemblyMate {
            id: "joint_slide".to_owned(),
            parent: anchor(
                "arm",
                [20.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                "rail",
            ),
            child: anchor(
                "carriage",
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                "shoe",
            ),
            kind: MateKind::Slider { offset: 0.0 },
        },
    ];

    for (angle, offset) in [(0.0, 5.0), (90.0, 10.0), (180.0, 2.5)] {
        apply_mate_value(&mut mates, "joint_rev", angle).expect("set revolute");
        apply_mate_value(&mut mates, "joint_slide", offset).expect("set slider");
        let solved = solve_mate_tree(&base, &mates).expect("sweep solve");
        let arm_p = solved.placements["arm"];
        let car_p = solved.placements["carriage"];
        let rad = angle.to_radians();
        let r = 20.0 + offset;
        assert_vec_close(
            [car_p.x, car_p.y, car_p.z],
            [r * rad.cos(), r * rad.sin(), 10.0],
            "swept carriage pos",
        );
        let arm_anchor_w = anchor_world_frame(&mates[0].child, arm_p).unwrap();
        assert_vec_close(
            arm_anchor_w.ref_axis,
            [rad.cos(), rad.sin(), 0.0],
            "swept arm ref_axis",
        );
    }

    assert_eq!(
        apply_mate_value(&mut mates, "missing", 1.0),
        Err(MateError::UnknownMate {
            id: "missing".to_owned()
        })
    );
    assert_eq!(
        apply_mate_value(&mut mates, "joint_rev", f64::NAN),
        Err(MateError::NonFinite)
    );
}

#[test]
fn cycles_multiple_parents_and_non_finite_values_are_refused() {
    let mut base = BTreeMap::new();
    base.insert("a".to_owned(), OccurrencePlacement::at_origin());
    base.insert("b".to_owned(), OccurrencePlacement::at_origin());
    base.insert("c".to_owned(), OccurrencePlacement::at_origin());

    // Self-loop
    let self_loop = vec![AssemblyMate {
        id: "self".to_owned(),
        parent: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
        child: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
        kind: MateKind::Coincident,
    }];
    assert!(matches!(
        solve_mate_tree(&base, &self_loop),
        Err(MateError::Cycle { .. })
    ));

    // A -> B -> C -> A cycle
    let cycle = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m3".to_owned(),
            parent: anchor("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
    ];
    match solve_mate_tree(&base, &cycle) {
        Err(MateError::Cycle { chain }) => {
            assert_eq!(chain.first(), chain.last());
            assert!(chain.len() >= 4);
        }
        other => panic!("expected Cycle, got {other:?}"),
    }

    // Multiple parents on C
    let multi_parent = vec![
        AssemblyMate {
            id: "m1".to_owned(),
            parent: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "m2".to_owned(),
            parent: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
    ];
    assert!(matches!(
        solve_mate_tree(&base, &multi_parent),
        Err(MateError::MultipleParents { .. })
    ));

    // Non-finite scalar & origin
    let non_finite_scalar = vec![AssemblyMate {
        id: "m1".to_owned(),
        parent: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
        child: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
        kind: MateKind::Distance {
            value: f64::INFINITY,
        },
    }];
    assert_eq!(
        solve_mate_tree(&base, &non_finite_scalar),
        Err(MateError::NonFinite)
    );

    let non_finite_anchor = vec![AssemblyMate {
        id: "m1".to_owned(),
        parent: anchor(
            "a",
            [f64::NAN, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            "p",
        ),
        child: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
        kind: MateKind::Coincident,
    }];
    assert_eq!(
        solve_mate_tree(&base, &non_finite_anchor),
        Err(MateError::NonFinite)
    );

    // Duplicate mate ID
    let dup_id = vec![
        AssemblyMate {
            id: "dup".to_owned(),
            parent: anchor("a", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
        AssemblyMate {
            id: "dup".to_owned(),
            parent: anchor("b", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "p"),
            child: anchor("c", [0.0; 3], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], "c"),
            kind: MateKind::Coincident,
        },
    ];
    assert_eq!(
        solve_mate_tree(&base, &dup_id),
        Err(MateError::DuplicateMateId {
            id: "dup".to_owned()
        })
    );
}

#[test]
fn mate_commands_enforce_closed_schemas_and_validate_records() {
    assert!(ASSEMBLY.contains(&MATE));
    assert!(ASSEMBLY.contains(&REMOVE_MATE));
    assert!(ASSEMBLY.contains(&SET_MATE_VALUE));

    let mate_params = MateParams {
        id: "m1".to_owned(),
        parent: anchor(
            "base",
            [0.0, 0.0, 5.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            "top",
        ),
        child: anchor(
            "lid",
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 1.0],
            [1.0, 0.0, 0.0],
            "bot",
        ),
        kind: MateKind::Distance { value: 2.5 },
    };
    let value = serde_json::to_value(&mate_params).expect("serialize MateParams");
    validate_record(MATE, &value).expect("valid mate record");

    let remove_value = serde_json::to_value(RemoveMateParams {
        id: "m1".to_owned(),
    })
    .unwrap();
    validate_record(REMOVE_MATE, &remove_value).expect("valid remove_mate record");

    let set_value = serde_json::to_value(SetMateValueParams {
        id: "m1".to_owned(),
        value: 45.0,
    })
    .unwrap();
    validate_record(SET_MATE_VALUE, &set_value).expect("valid set_mate_value record");

    // deny_unknown_fields on MateParams, TopologyAnchor, MateKind, RemoveMateParams, SetMateValueParams
    assert!(
        serde_json::from_value::<MateParams>(json!({
            "id": "m1",
            "parent": {
                "entity": "a", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0],
                "ref_axis": [1.0, 0.0, 0.0], "label": "top"
            },
            "child": {
                "entity": "b", "origin": [0.0, 0.0, 0.0], "normal": [0.0, 0.0, 1.0],
                "ref_axis": [1.0, 0.0, 0.0], "label": "bot"
            },
            "kind": { "kind": "coincident" },
            "extra": true
        }))
        .is_err()
    );
    assert!(
        serde_json::from_value::<MateKind>(json!({ "kind": "coincident", "value": 1.0 })).is_err()
    );
    assert!(serde_json::from_value::<RemoveMateParams>(json!({ "id": "m1", "extra": 1 })).is_err());
    assert!(
        serde_json::from_value::<SetMateValueParams>(
            json!({ "id": "m1", "value": 1.0, "extra": 1 })
        )
        .is_err()
    );
    assert!(validate_record(SET_MATE_VALUE, &json!({ "id": " ", "value": 1.0 })).is_err());
    assert!(validate_record(REMOVE_MATE, &json!({ "id": "" })).is_err());
}

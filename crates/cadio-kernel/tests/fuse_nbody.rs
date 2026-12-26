//! Simultaneous N-body cellular partitioning integration tests (Wave 2B Track 2B-2).

#![allow(clippy::expect_used, reason = "integration test fixtures")]

use std::collections::BTreeSet;
use std::f64::consts::PI;

use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::cell_tracker::CellTracker;
use cadio_kernel::fuse::{FuseOptions, cellular_partition_nbody, general_fuse_many};
use cadio_kernel::mass;
use cadio_kernel::tessellate::{is_closed, mesh_volume, tessellate};
use cadio_kernel::validate::validate;
use cadio_kernel::{Limit, extrude_on};
use cadio_model::{
    Body, BodyKind, Builder, CurveDef, CurveRef, Edge, Face, Loop, Plane, Point3, Profile, Sense,
    Shell, SurfaceDef, SurfaceRef, Tolerance, Vector3, Vertex,
};

fn box_from_bounds(min: Point3, max: Point3) -> Body {
    let center = Point3::new(
        0.5 * (min.x + max.x),
        0.5 * (min.y + max.y),
        0.5 * (min.z + max.z),
    );
    let sx = max.x - min.x;
    let sy = max.y - min.y;
    let sz = max.z - min.z;
    extrude_on(
        &Profile::rectangle(sx, sy),
        Plane::new(
            center,
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(0.5 * sz),
        Limit::offset(0.5 * sz),
        Tolerance::default(),
    )
    .expect("box solid")
}

fn axis_cylinder(
    center: Point3,
    axis: Vector3,
    right: Vector3,
    radius: f64,
    half_len: f64,
) -> Body {
    extrude_on(
        &Profile::circle(radius),
        Plane::new(center, axis, right),
        Limit::offset(half_len),
        Limit::offset(half_len),
        Tolerance::default(),
    )
    .expect("cylinder solid")
}

fn assert_valid_closed_solid(body: &Body, label: &str) -> f64 {
    assert_eq!(body.kind, BodyKind::Solid, "{label}: expected Solid body");
    assert_eq!(
        validate(body),
        Ok(()),
        "{label}: geometric validation failed"
    );
    let mesh = tessellate(body, Tolerance::default()).expect("tessellate solid");
    assert!(is_closed(&mesh), "{label}: mesh must be watertight");
    mass::volume(body)
}

fn all_three_permutations() -> [[usize; 3]; 6] {
    [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ]
}

fn make_sheet_body() -> Body {
    let mut builder = Builder::new();
    let v0 = builder.id();
    let v1 = builder.id();
    let v2 = builder.id();
    let v3 = builder.id();
    let pts = [
        Point3::new(0.0, 0.0, 2.0),
        Point3::new(10.0, 0.0, 2.0),
        Point3::new(10.0, 10.0, 2.0),
        Point3::new(0.0, 10.0, 2.0),
    ];
    let vids = [v0, v1, v2, v3];
    let vertices: Vec<Vertex> = vids
        .iter()
        .zip(pts)
        .map(|(&id, point)| Vertex {
            id,
            point,
            tolerance: Tolerance::default(),
        })
        .collect();
    let mut curves = Vec::new();
    let mut edges = Vec::new();
    for i in 0..4 {
        curves.push(CurveDef::line(pts[i], pts[(i + 1) % 4]));
        edges.push(Edge {
            id: builder.id(),
            curve: CurveRef(i),
            vertices: [vids[i], vids[(i + 1) % 4]],
            tolerance: Tolerance::default(),
        });
    }
    let coedges = edges
        .iter()
        .map(|e| cadio_model::Coedge {
            edge: e.id,
            sense: Sense::Forward,
            pcurve: None,
        })
        .collect();
    let face = Face {
        id: builder.id(),
        surface: SurfaceRef(0),
        sense: Sense::Forward,
        loops: vec![Loop {
            internal: false,
            split: None,
            coedges,
        }],
        domain: None,
        tolerance: Tolerance::default(),
    };
    Body {
        id: builder.id(),
        kind: BodyKind::Sheet,
        sweep: None,
        shells: vec![Shell::new(vec![face])],
        surfaces: vec![SurfaceDef::Plane {
            origin: Point3::new(0.0, 0.0, 2.0),
            normal: Vector3::new(0.0, 0.0, 1.0),
        }],
        curves,
        edges,
        vertices,
        tolerance: Tolerance::default(),
    }
}

fn make_wire_body() -> Body {
    let mut builder = Builder::new();
    let v0 = builder.id();
    let v1 = builder.id();
    let p0 = Point3::new(0.0, 0.0, 0.0);
    let p1 = Point3::new(10.0, 0.0, 0.0);
    let edge = Edge {
        id: builder.id(),
        curve: CurveRef(0),
        vertices: [v0, v1],
        tolerance: Tolerance::default(),
    };
    Body {
        id: builder.id(),
        kind: BodyKind::Wire,
        sweep: None,
        shells: Vec::new(),
        surfaces: Vec::new(),
        curves: vec![CurveDef::line(p0, p1)],
        edges: vec![edge],
        vertices: vec![
            Vertex {
                id: v0,
                point: p0,
                tolerance: Tolerance::default(),
            },
            Vertex {
                id: v1,
                point: p1,
                tolerance: Tolerance::default(),
            },
        ],
        tolerance: Tolerance::default(),
    }
}

#[test]
fn tri_axial_three_cylinder_steinmetz_intersection_invariant_across_all_permutations() {
    let radius = 10.0;
    let half_len = 20.0;
    let origin = Point3::new(0.0, 0.0, 0.0);
    let cyl_x = axis_cylinder(
        origin,
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        radius,
        half_len,
    );
    let cyl_y = axis_cylinder(
        origin,
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
        half_len,
    );
    let cyl_z = axis_cylinder(
        origin,
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        radius,
        half_len,
    );
    let operands = [&cyl_x, &cyl_y, &cyl_z];
    let exact = 8.0 * (2.0 - 2.0_f64.sqrt()) * radius.powi(3);
    let tol = Tolerance::default();

    let mut volumes = Vec::new();
    for perm in all_three_permutations() {
        let ordered = [operands[perm[0]], operands[perm[1]], operands[perm[2]]];
        let res = general_fuse_many(
            &ordered,
            BooleanOperation::Intersection,
            FuseOptions::default(),
            tol,
        )
        .unwrap_or_else(|e| panic!("3-cylinder Steinmetz intersection perm {perm:?} failed: {e}"));

        let vol = assert_valid_closed_solid(&res.body, &format!("steinmetz perm {perm:?}"));
        let mesh = tessellate(&res.body, tol).expect("tessellate steinmetz");
        let mvol = mesh_volume(&mesh);
        let rel_err = (vol - exact).abs() / exact;
        assert!(
            rel_err <= 1e-4,
            "perm {perm:?}: analytic volume {vol:.6} vs exact {exact:.6} (rel err {rel_err:.2e})"
        );
        let mesh_rel = (mvol - exact).abs() / exact;
        assert!(
            mesh_rel <= 2e-2,
            "perm {perm:?}: mesh volume {mvol:.6} vs exact {exact:.6} (rel err {mesh_rel:.2e})"
        );
        volumes.push(vol);
    }

    let v0 = volumes[0];
    for (idx, &v) in volumes.iter().enumerate() {
        let spread = (v - v0).abs() / exact;
        assert!(
            spread <= 1e-5,
            "permutation {idx} drifted: {v:.6} vs {v0:.6} (rel spread {spread:.2e})"
        );
    }
}

#[test]
fn tri_axial_three_cylinder_union_invariant_across_permutations() {
    let radius = 6.0;
    let half_len = 15.0;
    let origin = Point3::new(0.0, 0.0, 0.0);
    let cyl_x = axis_cylinder(
        origin,
        Vector3::new(1.0, 0.0, 0.0),
        Vector3::new(0.0, 1.0, 0.0),
        radius,
        half_len,
    );
    let cyl_y = axis_cylinder(
        origin,
        Vector3::new(0.0, 1.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        radius,
        half_len,
    );
    let cyl_z = axis_cylinder(
        origin,
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        radius,
        half_len,
    );
    let operands = [&cyl_x, &cyl_y, &cyl_z];

    let v_cyl = PI * radius * radius * (2.0 * half_len);
    let v_bicyl = (16.0 / 3.0) * radius.powi(3);
    let v_tricyl = 8.0 * (2.0 - 2.0_f64.sqrt()) * radius.powi(3);
    let exact = 3.0 * v_cyl - 3.0 * v_bicyl + v_tricyl;
    let tol = Tolerance::default();

    let mut volumes = Vec::new();
    for perm in [[0, 1, 2], [1, 2, 0], [2, 0, 1]] {
        let ordered = [operands[perm[0]], operands[perm[1]], operands[perm[2]]];
        let res = general_fuse_many(
            &ordered,
            BooleanOperation::Union,
            FuseOptions::default(),
            tol,
        )
        .unwrap_or_else(|e| panic!("3-cylinder union perm {perm:?} failed: {e}"));
        let vol = assert_valid_closed_solid(&res.body, &format!("3-cyl union perm {perm:?}"));
        let rel_err = (vol - exact).abs() / exact;
        assert!(
            rel_err <= 1e-4,
            "3-cyl union perm {perm:?}: vol {vol:.6} vs exact {exact:.6} (rel err {rel_err:.2e})"
        );
        volumes.push(vol);
    }

    let spread = (volumes[0] - volumes[1])
        .abs()
        .max((volumes[0] - volumes[2]).abs())
        / exact;
    assert!(spread <= 1e-5, "3-cylinder union order spread {spread:.2e}");
}

#[test]
fn three_overlapping_boxes_coincident_plane_triple_vertex_all_six_permutations() {
    // All three boxes share the coincident plane z = 0 and meet at interior triple vertices.
    let a = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 10.0, 10.0));
    let b = box_from_bounds(Point3::new(4.0, 0.0, 0.0), Point3::new(14.0, 10.0, 8.0));
    let c = box_from_bounds(Point3::new(0.0, 4.0, 0.0), Point3::new(10.0, 14.0, 6.0));
    let operands = [&a, &b, &c];
    let exact_union = 1560.0;
    let exact_intersection = 216.0;
    let tol = Tolerance::default();

    for perm in all_three_permutations() {
        let ordered = [operands[perm[0]], operands[perm[1]], operands[perm[2]]];

        let u_res = general_fuse_many(
            &ordered,
            BooleanOperation::Union,
            FuseOptions::default(),
            tol,
        )
        .unwrap_or_else(|e| panic!("3-box union perm {perm:?} failed: {e}"));
        let u_vol = assert_valid_closed_solid(&u_res.body, &format!("3-box union {perm:?}"));
        assert!(
            (u_vol - exact_union).abs() <= exact_union * 1e-5,
            "3-box union perm {perm:?}: {u_vol} vs {exact_union}"
        );

        let i_res = general_fuse_many(
            &ordered,
            BooleanOperation::Intersection,
            FuseOptions::default(),
            tol,
        )
        .unwrap_or_else(|e| panic!("3-box intersection perm {perm:?} failed: {e}"));
        let i_vol = assert_valid_closed_solid(&i_res.body, &format!("3-box intersection {perm:?}"));
        assert!(
            (i_vol - exact_intersection).abs() <= exact_intersection * 1e-5,
            "3-box intersection perm {perm:?}: {i_vol} vs {exact_intersection}"
        );
    }
}

#[test]
fn simultaneous_three_tool_overlapping_removal_and_journal_lineage() {
    let stock = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(30.0, 30.0, 20.0));
    let tool1 = box_from_bounds(Point3::new(5.0, 11.0, 8.0), Point3::new(25.0, 19.0, 25.0));
    let tool2 = box_from_bounds(Point3::new(11.0, 5.0, 8.0), Point3::new(19.0, 25.0, 25.0));
    let tool3 = box_from_bounds(Point3::new(12.0, 12.0, -5.0), Point3::new(18.0, 18.0, 25.0));

    let tol = Tolerance::default();
    let res = general_fuse_many(
        &[&stock, &tool1, &tool2, &tool3],
        BooleanOperation::Removal,
        FuseOptions::default(),
        tol,
    )
    .expect("simultaneous 3-tool overlapping removal");

    let exact_remaining = 14_640.0;
    let vol = assert_valid_closed_solid(&res.body, "3-tool removal");
    assert!(
        (vol - exact_remaining).abs() <= exact_remaining * 1e-5,
        "3-tool removal volume {vol} vs exact {exact_remaining}"
    );

    // Verify composed TopologyJournal lineage through CellTracker.
    let mut tracker = CellTracker::new();
    tracker.push_journal_with_bodies(&res.journal, &stock, &res.body);
    let result_faces: BTreeSet<_> = res
        .body
        .shells
        .iter()
        .flat_map(|s| s.faces.iter().map(|f| f.id))
        .collect();
    let mut tracked_stock_descendants = 0usize;
    for face in stock.shells.iter().flat_map(|s| &s.faces) {
        let descendants = tracker.equivalent_cells(face.id);
        for d in &descendants {
            assert!(
                result_faces.contains(d),
                "tracked descendant {d:?} of stock face {:?} missing from result",
                face.id
            );
        }
        tracked_stock_descendants += descendants.len();
    }
    assert!(
        tracked_stock_descendants >= 6,
        "expected stock faces to survive with tracked lineage, got {tracked_stock_descendants}"
    );
}

#[test]
fn simultaneous_nbody_assemble_non_manifold_and_cell_tracker() {
    let a = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 10.0, 10.0));
    let b = box_from_bounds(Point3::new(4.0, 0.0, 0.0), Point3::new(14.0, 10.0, 8.0));
    let c = box_from_bounds(Point3::new(0.0, 4.0, 0.0), Point3::new(10.0, 14.0, 6.0));
    let tol = Tolerance::default();

    let partition = cellular_partition_nbody(&[&a, &b, &c], FuseOptions::default(), tol)
        .expect("simultaneous N-body non-manifold partition");

    assert_eq!(partition.body.kind, BodyKind::NonManifold);
    assert_eq!(
        validate(&partition.body),
        Ok(()),
        "non-manifold cellular complex must validate cleanly"
    );
    assert_eq!(
        partition.cells.len(),
        partition
            .body
            .shells
            .iter()
            .map(|s| s.faces.len())
            .sum::<usize>()
    );

    let has_exterior = partition
        .cells
        .iter()
        .any(|c| c.plus_operands.is_empty() && !c.minus_operands.is_empty());
    let has_internal = partition
        .cells
        .iter()
        .any(|c| !c.plus_operands.is_empty() && !c.minus_operands.is_empty());
    let has_triple_core_wall = partition
        .cells
        .iter()
        .any(|c| c.minus_operands.count() == 3 || c.plus_operands.count() == 3);
    assert!(
        has_exterior,
        "partition must contain exterior boundary cells"
    );
    assert!(
        has_internal,
        "partition must contain shared internal partition walls"
    );
    assert!(
        has_triple_core_wall,
        "partition must identify cells bounding the 3-operand overlap core"
    );

    // Every original face of operand 0 must map to at least one partition face in CellTracker.
    for face in a.shells.iter().flat_map(|s| &s.faces) {
        let children = partition.tracker.equivalent_cells(face.id);
        assert!(
            !children.is_empty(),
            "operand 0 face {:?} must have partition descendants in CellTracker",
            face.id
        );
    }
}

#[test]
fn disjoint_component_shortcuts_union_removal_and_intersection() {
    let a = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(4.0, 4.0, 4.0));
    let b = box_from_bounds(Point3::new(20.0, 0.0, 0.0), Point3::new(25.0, 4.0, 4.0));
    let c = box_from_bounds(Point3::new(40.0, 0.0, 0.0), Point3::new(46.0, 4.0, 4.0));
    let tol = Tolerance::default();

    let u = general_fuse_many(
        &[&a, &b, &c],
        BooleanOperation::Union,
        FuseOptions::default(),
        tol,
    )
    .expect("disjoint 3-body union");
    let u_vol = assert_valid_closed_solid(&u.body, "disjoint union");
    let expected_u = 64.0 + 80.0 + 96.0;
    assert!((u_vol - expected_u).abs() <= 1e-4);

    let r = general_fuse_many(
        &[&a, &b, &c],
        BooleanOperation::Removal,
        FuseOptions::default(),
        tol,
    )
    .expect("disjoint 3-body removal");
    let r_vol = assert_valid_closed_solid(&r.body, "disjoint removal");
    assert!((r_vol - 64.0).abs() <= 1e-4);

    let i = general_fuse_many(
        &[&a, &b, &c],
        BooleanOperation::Intersection,
        FuseOptions::default(),
        tol,
    );
    assert!(
        i.is_err(),
        "disjoint 3-body intersection must return an explicit error"
    );
}

#[test]
fn negative_controls_empty_triple_intersection_non_solid_and_invalid_tolerance() {
    let tol = Tolerance::default();

    // 1. Pairwise-overlapping cylinders arranged in an equilateral triangle with empty 3-way core:
    // circumradius 5.0 => pairwise center distance 5*sqrt(3) ~= 8.66 < 2 * 4.5 = 9.0,
    // while distance from origin to every center is 5.0 > 4.5 => empty triple intersection.
    let r_cyl = 4.5;
    let ring = 5.0;
    let c0 = axis_cylinder(
        Point3::new(ring, 0.0, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        r_cyl,
        10.0,
    );
    let c1 = axis_cylinder(
        Point3::new(-0.5 * ring, 0.5 * 3.0_f64.sqrt() * ring, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        r_cyl,
        10.0,
    );
    let c2 = axis_cylinder(
        Point3::new(-0.5 * ring, -0.5 * 3.0_f64.sqrt() * ring, 0.0),
        Vector3::new(0.0, 0.0, 1.0),
        Vector3::new(1.0, 0.0, 0.0),
        r_cyl,
        10.0,
    );
    let empty_triple = general_fuse_many(
        &[&c0, &c1, &c2],
        BooleanOperation::Intersection,
        FuseOptions::default(),
        tol,
    );
    assert!(
        empty_triple.is_err(),
        "empty 3-way intersection of pairwise-overlapping solids must refuse explicitly"
    );

    // 2. Non-solid operands (Sheet and Wire) must be explicitly refused for N >= 3.
    let b0 = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(5.0, 5.0, 5.0));
    let b1 = box_from_bounds(Point3::new(2.0, 0.0, 0.0), Point3::new(7.0, 5.0, 5.0));
    let sheet = make_sheet_body();
    let wire = make_wire_body();
    assert!(
        general_fuse_many(
            &[&b0, &b1, &sheet],
            BooleanOperation::Union,
            FuseOptions::default(),
            tol,
        )
        .is_err(),
        "Sheet operand in N>=3 general_fuse_many must refuse explicitly"
    );
    assert!(
        general_fuse_many(
            &[&b0, &b1, &wire],
            BooleanOperation::Union,
            FuseOptions::default(),
            tol,
        )
        .is_err(),
        "Wire operand in N>=3 general_fuse_many must refuse explicitly"
    );

    // 3. Invalid tolerance & empty operand list must be refused.
    assert!(
        Tolerance::stated(0.0, 1e-9, 1e-4).is_none(),
        "Tolerance::stated must refuse zero linear tolerance"
    );
    assert!(
        Tolerance::stated(-1e-6, 1e-9, 1e-4).is_none(),
        "Tolerance::stated must refuse negative linear tolerance"
    );
    assert!(
        general_fuse_many(&[], BooleanOperation::Union, FuseOptions::default(), tol).is_err(),
        "empty operand list must refuse explicitly"
    );
    assert!(
        cellular_partition_nbody(&[&b0], FuseOptions::default(), tol).is_err(),
        "cellular_partition_nbody with fewer than 2 operands must refuse explicitly"
    );

    // 4. Three solids forming a non-manifold edge/corner pinch (checkerboard boxes touching only
    // along an edge on top of a base slab) must refuse rather than emit an invalid solid.
    let base = box_from_bounds(Point3::new(0.0, 0.0, -5.0), Point3::new(10.0, 10.0, 0.0));
    let corner_a = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(5.0, 5.0, 5.0));
    let corner_b = box_from_bounds(Point3::new(5.0, 5.0, 0.0), Point3::new(10.0, 10.0, 5.0));
    let pinch = general_fuse_many(
        &[&base, &corner_a, &corner_b],
        BooleanOperation::Union,
        FuseOptions::default(),
        tol,
    );
    assert!(
        pinch.is_err(),
        "3-way non-manifold edge/vertex pinch must return an explicit typed error"
    );
}

#[test]
fn k0_determinism_nbody_boolean_is_byte_identical_across_runs() {
    let a = box_from_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(10.0, 10.0, 10.0));
    let b = box_from_bounds(Point3::new(4.0, 0.0, 0.0), Point3::new(14.0, 10.0, 8.0));
    let c = box_from_bounds(Point3::new(0.0, 4.0, 0.0), Point3::new(10.0, 14.0, 6.0));
    let tol = Tolerance::default();

    let first = general_fuse_many(
        &[&a, &b, &c],
        BooleanOperation::Union,
        FuseOptions::default(),
        tol,
    )
    .expect("first union");
    let second = general_fuse_many(
        &[&a, &b, &c],
        BooleanOperation::Union,
        FuseOptions::default(),
        tol,
    )
    .expect("second union");
    assert_eq!(
        first.body, second.body,
        "K0: N-body result Body must be identical"
    );
    assert_eq!(
        first.journal, second.journal,
        "K0: N-body TopologyJournal must be identical"
    );
}

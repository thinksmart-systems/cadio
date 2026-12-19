//! Self-authored deterministic synthetic STEP corpus generator (50+ diverse files).

use std::f64::consts::{FRAC_1_SQRT_2, TAU};
use std::fs;
use std::path::{Path, PathBuf};

use cadio_exchange::step::{
    StepAssemblyChild, StepAssemblyNode, StepExportAssembly, StepNestedAssembly, StepPartSpec,
    write_step, write_step_assembly, write_step_nested_assembly,
};
use cadio_kernel::blend::{chamfer_edges, fillet_edges};
use cadio_kernel::capability::BooleanOperation;
use cadio_kernel::loft::{
    LoftOptions, LoftSection, SweepOptions, loft_sections, loft_sections_with_options,
    sweep_along_curve,
};
use cadio_kernel::revolve::{plane_for, ring_profile};
use cadio_kernel::shell::shell;
use cadio_kernel::solid_boolean::combine_bodies;
use cadio_kernel::sweep::{sweep_along, sweep_with_guides};
use cadio_kernel::{Hole, Limit, Rod, extrude, extrude_on, revolve, union_through_rod};
use cadio_model::commands::ShellParams;
use cadio_model::{
    Axis, Body, CurveDef, EntityId, NurbsCurve, OccurrencePlacement, Plane, Point3, Profile,
    Segment, Tolerance, Unit, Vector3,
};

use crate::ensure_synthetic_outside_repo;
use crate::synth_geom::{
    cw_circle_hole, cw_rect_hole, plane_z, polygon_profile, rotated_square_profile,
    rounded_square_profile, synth_bicubic_pillow, synth_box, synth_cylinder, synth_hemisphere,
    synth_nurbs_pillow, synth_sphere_ball, synth_torus,
};

pub(crate) fn generate_synthetic_corpus(out_dir: &Path) -> Result<Vec<PathBuf>, String> {
    ensure_synthetic_outside_repo(out_dir)?;
    fs::create_dir_all(out_dir)
        .map_err(|e| format!("failed to create {}: {e}", out_dir.display()))?;

    let tol = Tolerance::default();
    let xz_plane = plane_for(Axis::Z);
    let tilted_plane = Plane::new(
        Point3::new(3.0, -2.0, 5.0),
        Vector3::new(0.0, 0.5, 0.866_025_403_784_438_6),
        Vector3::new(1.0, 0.0, 0.0),
    );

    let mut single_bodies: Vec<(&str, Body)> = Vec::with_capacity(48);

    // 1. Boxes (4)
    single_bodies.push(("01_box_unit.step", synth_box(10.0, 10.0, 10.0)?));
    single_bodies.push(("02_box_rectangular.step", synth_box(40.0, 20.0, 8.0)?));
    single_bodies.push(("03_box_thin_plate.step", synth_box(60.0, 30.0, 1.5)?));
    single_bodies.push((
        "04_box_tilted_plane.step",
        extrude_on(
            &Profile::rectangle(16.0, 12.0),
            tilted_plane,
            Limit::offset(5.0),
            Limit::offset(5.0),
            tol,
        )
        .map_err(|e| format!("tilted box: {e}"))?,
    ));

    // 2. Cylinders (4)
    single_bodies.push(("05_cylinder_standard.step", synth_cylinder(8.0, 20.0)?));
    single_bodies.push(("06_cylinder_slender.step", synth_cylinder(1.5, 40.0)?));
    single_bodies.push(("07_cylinder_disk.step", synth_cylinder(25.0, 3.0)?));
    single_bodies.push((
        "08_cylinder_tilted.step",
        extrude_on(
            &Profile::circle(6.0),
            tilted_plane,
            Limit::offset(9.0),
            Limit::offset(9.0),
            tol,
        )
        .map_err(|e| format!("tilted cylinder: {e}"))?,
    ));

    // 3. Cones (3)
    let cone_frustum = polygon_profile(&[(1.0, 0.0), (10.0, 0.0), (4.0, 15.0), (1.0, 15.0)]);
    single_bodies.push((
        "09_cone_revolve_frustum.step",
        revolve(&cone_frustum, xz_plane, Axis::Z, tol).map_err(|e| format!("cone1: {e}"))?,
    ));
    let steep_cone = polygon_profile(&[(0.8, 0.0), (12.0, 0.0), (1.2, 24.0), (0.8, 24.0)]);
    single_bodies.push((
        "10_cone_steep_frustum.step",
        revolve(&steep_cone, xz_plane, Axis::Z, tol).map_err(|e| format!("cone2: {e}"))?,
    ));
    let bicone = polygon_profile(&[
        (2.0, 0.0),
        (8.0, 0.0),
        (11.0, 6.0),
        (5.0, 14.0),
        (2.0, 14.0),
    ]);
    single_bodies.push((
        "11_cone_double_taper.step",
        revolve(&bicone, xz_plane, Axis::Z, tol).map_err(|e| format!("cone3: {e}"))?,
    ));

    // 4. Spheres (3)
    single_bodies.push(("12_sphere_ball_r10.step", synth_sphere_ball(10.0)));
    single_bodies.push(("13_sphere_ball_r25.step", synth_sphere_ball(25.0)));
    single_bodies.push(("14_sphere_hemisphere_r8.step", synth_hemisphere(8.0)));

    // 5. Tori (3)
    single_bodies.push(("15_torus_ring_10_3.step", synth_torus(10.0, 3.0)));
    single_bodies.push(("16_torus_thick_8_3p5.step", synth_torus(8.0, 3.5)));
    single_bodies.push(("17_torus_slender_20_2.step", synth_torus(20.0, 2.0)));

    // 6. Revolves (4)
    single_bodies.push((
        "18_revolve_annular_ring.step",
        revolve(&ring_profile(5.0, 12.0, 12.0, 10.0), xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve ring: {e}"))?,
    ));
    let stepped_bushing = polygon_profile(&[
        (3.0, 0.0),
        (10.0, 0.0),
        (10.0, 3.0),
        (6.0, 3.0),
        (6.0, 12.0),
        (3.0, 12.0),
    ]);
    single_bodies.push((
        "19_revolve_stepped_bushing.step",
        revolve(&stepped_bushing, xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve bushing: {e}"))?,
    ));
    let flanged_collar = polygon_profile(&[
        (4.0, 0.0),
        (8.0, 0.0),
        (8.0, 5.0),
        (14.0, 5.0),
        (14.0, 8.0),
        (8.0, 8.0),
        (8.0, 13.0),
        (4.0, 13.0),
    ]);
    single_bodies.push((
        "20_revolve_flanged_collar.step",
        revolve(&flanged_collar, xz_plane, Axis::Z, tol)
            .map_err(|e| format!("revolve collar: {e}"))?,
    ));
    let pulley = polygon_profile(&[
        (3.0, 0.0),
        (12.0, 0.0),
        (12.0, 2.0),
        (9.0, 5.0),
        (12.0, 8.0),
        (12.0, 10.0),
        (3.0, 10.0),
    ]);
    single_bodies.push((
        "21_revolve_grooved_pulley.step",
        revolve(&pulley, xz_plane, Axis::Z, tol).map_err(|e| format!("revolve pulley: {e}"))?,
    ));

    // 7. Lofts (4)
    single_bodies.push((
        "22_loft_two_section_frustum.step",
        loft_sections(
            &[
                LoftSection::new(Profile::rectangle(12.0, 12.0), plane_z(0.0)),
                LoftSection::new(Profile::rectangle(6.0, 8.0), plane_z(15.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft1: {e}"))?,
    ));
    single_bodies.push((
        "23_loft_three_section_bulge.step",
        loft_sections(
            &[
                LoftSection::new(Profile::rectangle(8.0, 8.0), plane_z(0.0)),
                LoftSection::new(Profile::rectangle(14.0, 12.0), plane_z(10.0)),
                LoftSection::new(Profile::rectangle(8.0, 8.0), plane_z(20.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft2: {e}"))?,
    ));
    single_bodies.push((
        "24_loft_twisted_square.step",
        loft_sections(
            &[
                LoftSection::new(rotated_square_profile(10.0, 0.0), plane_z(0.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.3), plane_z(8.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.6), plane_z(16.0)),
                LoftSection::new(rotated_square_profile(10.0, 0.9), plane_z(24.0)),
            ],
            tol,
        )
        .map_err(|e| format!("loft3: {e}"))?,
    ));
    single_bodies.push((
        "25_loft_rounded_tangent.step",
        loft_sections_with_options(
            &[
                LoftSection::new(rounded_square_profile(12.0, 2.0), plane_z(0.0)),
                LoftSection::new(rounded_square_profile(8.0, 1.5), plane_z(16.0)),
            ],
            LoftOptions {
                start_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
                end_tangent: Some(Vector3::new(0.0, 0.0, 1.0)),
                start_magnitude: 5.0,
                end_magnitude: 5.0,
                guides: Vec::new(),
            },
            tol,
        )
        .map_err(|e| format!("loft4: {e}"))?,
    ));

    // 8. Sweeps (4)
    single_bodies.push((
        "26_sweep_z_polyline.step",
        sweep_along(
            &Profile::rectangle(4.0, 4.0),
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(15.0, 0.0, 0.0),
                Point3::new(15.0, 15.0, 0.0),
                Point3::new(30.0, 15.0, 0.0),
            ],
            Vector3::new(0.0, 0.0, 1.0),
            tol,
        )
        .map_err(|e| format!("sweep1: {e}"))?,
    ));
    single_bodies.push((
        "27_sweep_l_polyline.step",
        sweep_along(
            &Profile::rectangle(6.0, 3.0),
            &[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(20.0, 0.0, 0.0),
                Point3::new(20.0, 20.0, 0.0),
            ],
            Vector3::new(0.0, 0.0, 1.0),
            tol,
        )
        .map_err(|e| format!("sweep2: {e}"))?,
    ));
    let cubic_spine = CurveDef::Nurbs(
        NurbsCurve::new(
            3,
            vec![
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 6.0, 8.0),
                Point3::new(8.0, -4.0, 16.0),
                Point3::new(8.0, 0.0, 24.0),
            ],
            vec![1.0; 4],
            vec![0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("cubic spine: {e}"))?,
    );
    single_bodies.push((
        "28_sweep_curved_nurbs_spine.step",
        sweep_along_curve(
            &rounded_square_profile(4.0, 0.8),
            &cubic_spine,
            SweepOptions::default(),
            tol,
        )
        .map_err(|e| format!("sweep3: {e}"))?,
    ));
    let twist_guide = CurveDef::Nurbs(
        NurbsCurve::new(
            2,
            vec![
                Point3::new(3.0, 0.0, 0.0),
                Point3::new(3.0, 3.0, 7.5),
                Point3::new(0.0, 3.0, 15.0),
            ],
            vec![1.0, FRAC_1_SQRT_2, 1.0],
            vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
        )
        .map_err(|e| format!("guide curve: {e}"))?,
    );
    let line_spine = CurveDef::Line {
        origin: Point3::new(0.0, 0.0, 0.0),
        direction: Vector3::new(0.0, 0.0, 1.0),
        length: 15.0,
    };
    single_bodies.push((
        "29_sweep_with_guide_twist.step",
        sweep_with_guides(
            &Profile::circle(1.5),
            &line_spine,
            &[twist_guide],
            Tolerance::for_scale(15.0),
        )
        .map_err(|e| format!("sweep4: {e}"))?,
    ));

    // 9. Multi-hole plates (4)
    single_bodies.push((
        "30_plate_one_hole.step",
        extrude(
            &Profile::rectangle(24.0, 24.0).with_holes(vec![cw_circle_hole(0.0, 0.0, 4.0, 16)]),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .map_err(|e| format!("plate1: {e}"))?,
    ));
    single_bodies.push((
        "31_plate_four_holes.step",
        extrude(
            &Profile::rectangle(30.0, 30.0).with_holes(vec![
                cw_circle_hole(-8.0, -8.0, 2.5, 12),
                cw_circle_hole(8.0, -8.0, 2.5, 12),
                cw_circle_hole(8.0, 8.0, 2.5, 12),
                cw_circle_hole(-8.0, 8.0, 2.5, 12),
            ]),
            Limit::offset(2.5),
            Limit::offset(2.5),
            tol,
        )
        .map_err(|e| format!("plate4: {e}"))?,
    ));
    let eight_holes: Vec<Vec<Segment>> = (0..8)
        .map(|i| {
            let a = i as f64 * TAU / 8.0;
            cw_circle_hole(14.0 * a.cos(), 14.0 * a.sin(), 2.0, 12)
        })
        .collect();
    single_bodies.push((
        "32_plate_eight_holes.step",
        extrude(
            &Profile::rectangle(40.0, 40.0).with_holes(eight_holes),
            Limit::offset(3.0),
            Limit::offset(3.0),
            tol,
        )
        .map_err(|e| format!("plate8: {e}"))?,
    ));
    single_bodies.push((
        "33_plate_slotted_cutouts.step",
        extrude(
            &Profile::rectangle(40.0, 24.0).with_holes(vec![
                cw_rect_hole(-9.0, 0.0, 8.0, 10.0),
                cw_rect_hole(9.0, 0.0, 8.0, 10.0),
            ]),
            Limit::offset(2.0),
            Limit::offset(2.0),
            tol,
        )
        .map_err(|e| format!("plate slots: {e}"))?,
    ));

    // 10. Boolean combinations (4)
    let base_a = synth_box(16.0, 16.0, 12.0)?;
    let shifted_b = extrude_on(
        &Profile::rectangle(12.0, 12.0),
        Plane::new(
            Point3::new(6.0, 6.0, 3.0),
            Vector3::new(0.0, 0.0, 1.0),
            Vector3::new(1.0, 0.0, 0.0),
        ),
        Limit::offset(6.0),
        Limit::offset(6.0),
        tol,
    )
    .map_err(|e| format!("bool shifted: {e}"))?;
    single_bodies.push((
        "34_bool_union_boxes.step",
        combine_bodies(&base_a, &shifted_b, BooleanOperation::Union, tol)
            .map_err(|e| format!("bool union: {e}"))?,
    ));
    let l_bracket = combine_bodies(&base_a, &shifted_b, BooleanOperation::Removal, tol)
        .map_err(|e| format!("bool cut: {e}"))?;
    single_bodies.push(("35_bool_cut_l_block.step", l_bracket.clone()));
    single_bodies.push((
        "36_bool_intersect_boxes.step",
        combine_bodies(&base_a, &shifted_b, BooleanOperation::Intersection, tol)
            .map_err(|e| format!("bool intersect: {e}"))?,
    ));
    single_bodies.push((
        "37_bool_box_with_rod_boss.step",
        union_through_rod(&base_a, Rod::new(Hole::at(0.0, 0.0, 3.0), -10.0, 10.0))
            .map_err(|e| format!("union rod: {e}"))?,
    ));

    // 11. Filleted & chamfered brackets (4)
    let fbox = synth_box(20.0, 14.0, 10.0)?;
    let one_edge = fbox.edges[0].id;
    single_bodies.push((
        "38_fillet_box_one_edge.step",
        fillet_edges(&fbox, &[one_edge], 1.5, tol)
            .map_err(|e| format!("fillet1: {e}"))?
            .body,
    ));
    let vert_edges: Vec<EntityId> = fbox
        .edges
        .iter()
        .filter(|e| {
            let p0 = fbox.vertex(e.vertices[0]).map(|v| v.point);
            let p1 = fbox.vertex(e.vertices[1]).map(|v| v.point);
            matches!((p0, p1), (Some(a), Some(b)) if (a.x - b.x).abs() < 1e-6 && (a.y - b.y).abs() < 1e-6)
        })
        .map(|e| e.id)
        .collect();
    single_bodies.push((
        "39_fillet_box_four_edges.step",
        fillet_edges(&fbox, &vert_edges, 2.0, tol)
            .map_err(|e| format!("fillet4: {e}"))?
            .body,
    ));
    let l_profile = polygon_profile(&[
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 6.0),
        (6.0, 6.0),
        (6.0, 20.0),
        (0.0, 20.0),
    ]);
    let l_extruded = extrude(&l_profile, Limit::offset(5.0), Limit::offset(5.0), tol)
        .map_err(|e| format!("l_extruded: {e}"))?;
    let concave_edge = l_extruded
        .edges
        .iter()
        .find(|e| {
            let p0 = l_extruded.vertex(e.vertices[0]).map(|v| v.point);
            let p1 = l_extruded.vertex(e.vertices[1]).map(|v| v.point);
            matches!((p0, p1), (Some(a), Some(b))
                if (a.x - 6.0).abs() < 1e-6
                    && (a.y - 6.0).abs() < 1e-6
                    && (b.x - 6.0).abs() < 1e-6
                    && (b.y - 6.0).abs() < 1e-6)
        })
        .map(|e| e.id)
        .ok_or_else(|| "missing concave edge on L-bracket".to_string())?;
    single_bodies.push((
        "40_fillet_l_bracket.step",
        fillet_edges(&l_extruded, &[concave_edge], 1.5, tol)
            .map_err(|e| format!("fillet bracket: {e}"))?
            .body,
    ));
    single_bodies.push((
        "41_chamfer_box_edge.step",
        chamfer_edges(&fbox, &[one_edge], 1.5, tol)
            .map_err(|e| format!("chamfer: {e}"))?
            .body,
    ));

    // 12. Shelled boxes & cylinders (3)
    let shell_src = synth_box(24.0, 18.0, 12.0)?;
    single_bodies.push((
        "42_shell_box_open_top.step",
        shell(
            &shell_src,
            &ShellParams::new("open_top", 1.5, Some("top".to_owned())),
            tol,
        )
        .map_err(|e| format!("shell open top: {e}"))?,
    ));
    single_bodies.push((
        "43_shell_box_closed_hollow.step",
        shell(
            &shell_src,
            &ShellParams::new("closed_hollow", 2.0, None),
            tol,
        )
        .map_err(|e| format!("shell closed: {e}"))?,
    ));
    let cyl_src = synth_cylinder(10.0, 16.0)?;
    single_bodies.push((
        "44_shell_cylinder_cup.step",
        shell(
            &cyl_src,
            &ShellParams::new("cyl_cup", 1.5, Some("top".to_owned())),
            tol,
        )
        .map_err(|e| format!("shell cyl cup: {e}"))?,
    ));

    // 13. Rational / polynomial NURBS (4)
    single_bodies.push((
        "45_nurbs_poly_pillow.step",
        synth_nurbs_pillow(6.0, 3.0, 1.0)?,
    ));
    single_bodies.push((
        "46_nurbs_rational_pillow.step",
        synth_nurbs_pillow(6.0, 3.0, 2.2)?,
    ));
    single_bodies.push((
        "47_nurbs_bicubic_pillow.step",
        synth_bicubic_pillow(8.0, 3.5)?,
    ));
    let mut nurbs_edge_box = synth_box(20.0, 10.0, 10.0)?;
    let (v0_id, v1_id, curve_ref) = (
        nurbs_edge_box.edges[0].vertices[0],
        nurbs_edge_box.edges[0].vertices[1],
        nurbs_edge_box.edges[0].curve,
    );
    let p0 = nurbs_edge_box
        .vertex(v0_id)
        .map_or(Point3::new(0.0, 0.0, 0.0), |v| v.point);
    let p1 = nurbs_edge_box
        .vertex(v1_id)
        .map_or(Point3::new(1.0, 0.0, 0.0), |v| v.point);
    let mid = Point3::new(
        0.5 * (p0.x + p1.x),
        0.5 * (p0.y + p1.y),
        0.5 * (p0.z + p1.z),
    );
    let rat_curve = NurbsCurve::new(
        2,
        vec![p0, mid, p1],
        vec![1.0, 1.5, 1.0],
        vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
    )
    .map_err(|e| format!("rat edge curve: {e}"))?;
    nurbs_edge_box.curves[curve_ref.0] = CurveDef::Nurbs(rat_curve);
    single_bodies.push(("48_nurbs_rational_edge_box.step", nurbs_edge_box));

    let mut written_paths = Vec::with_capacity(52);
    for (filename, body) in &single_bodies {
        let out_path = out_dir.join(filename);
        write_step(&out_path, body, Unit::Millimetre)
            .map_err(|e| format!("write_step({filename}): {e}"))?;
        written_paths.push(out_path);
    }

    // 14. Multi-body assemblies (4 files -> 52 total synthetic STEP files)
    let asm_plate = synth_box(30.0, 20.0, 4.0)?;
    let asm_pin = synth_cylinder(3.0, 12.0)?;
    let asm_filleted = single_bodies
        .iter()
        .find(|(n, _)| *n == "38_fillet_box_one_edge.step")
        .map(|(_, b)| b.clone())
        .ok_or_else(|| "missing filleted part".to_string())?;

    let asm1 = StepExportAssembly {
        name: "synth_plate_pin_asm".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![
            StepPartSpec {
                name: "base_plate".to_owned(),
                body: asm_plate.clone(),
                color_rgb: Some([0.2, 0.45, 0.85]),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepPartSpec {
                name: "dowel_pin".to_owned(),
                body: asm_pin.clone(),
                color_rgb: Some([0.9, 0.3, 0.15]),
                placements: vec![
                    OccurrencePlacement {
                        x: 10.0,
                        y: 5.0,
                        z: 4.0,
                        spin: 0.0,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                    OccurrencePlacement {
                        x: -10.0,
                        y: -5.0,
                        z: 4.0,
                        spin: 0.0,
                        tilt: 0.0,
                        roll: 0.0,
                    },
                ],
            },
        ],
    };
    let p49 = out_dir.join("49_asm_two_part_plate_pins.step");
    write_step_assembly(&p49, &asm1).map_err(|e| format!("write_step_assembly(49): {e}"))?;
    written_paths.push(p49);

    let asm2 = StepExportAssembly {
        name: "synth_three_part_bracket_asm".to_owned(),
        unit: Unit::Millimetre,
        parts: vec![
            StepPartSpec {
                name: "plate".to_owned(),
                body: asm_plate.clone(),
                color_rgb: Some([0.3, 0.6, 0.4]),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepPartSpec {
                name: "filleted_block".to_owned(),
                body: asm_filleted,
                color_rgb: Some([0.7, 0.5, 0.2]),
                placements: vec![OccurrencePlacement {
                    x: 25.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
            StepPartSpec {
                name: "guide_pin".to_owned(),
                body: asm_pin.clone(),
                color_rgb: Some([0.85, 0.2, 0.2]),
                placements: vec![OccurrencePlacement {
                    x: -20.0,
                    y: 10.0,
                    z: 0.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let p50 = out_dir.join("50_asm_three_part_bracket.step");
    write_step_assembly(&p50, &asm2).map_err(|e| format!("write_step_assembly(50): {e}"))?;
    written_paths.push(p50);

    let sub_cluster = StepAssemblyNode::SubAssembly {
        name: "pin_pair".to_owned(),
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(StepAssemblyNode::Part {
                name: "pin".to_owned(),
                body: Box::new(asm_pin.clone()),
                color_rgb: Some([0.8, 0.25, 0.2]),
            }),
            placements: vec![
                OccurrencePlacement {
                    x: 5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: -5.0,
                    y: 0.0,
                    z: 2.0,
                    spin: -15.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };
    let nested_2 = StepNestedAssembly {
        name: "synth_nested_two_level".to_owned(),
        unit: Unit::Millimetre,
        children: vec![
            StepAssemblyChild {
                node: std::sync::Arc::new(StepAssemblyNode::Part {
                    name: "carrier_plate".to_owned(),
                    body: Box::new(asm_plate.clone()),
                    color_rgb: Some([0.2, 0.4, 0.8]),
                }),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepAssemblyChild {
                node: std::sync::Arc::new(sub_cluster.clone()),
                placements: vec![OccurrencePlacement {
                    x: 15.0,
                    y: 10.0,
                    z: 0.0,
                    spin: 45.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let p51 = out_dir.join("51_asm_nested_two_level.step");
    write_step_nested_assembly(&p51, &nested_2)
        .map_err(|e| format!("write_step_nested_assembly(51): {e}"))?;
    written_paths.push(p51);

    let module_sub = StepAssemblyNode::SubAssembly {
        name: "module_unit".to_owned(),
        children: vec![
            StepAssemblyChild {
                node: std::sync::Arc::new(StepAssemblyNode::Part {
                    name: "base".to_owned(),
                    body: Box::new(asm_plate),
                    color_rgb: Some([0.25, 0.5, 0.75]),
                }),
                placements: vec![OccurrencePlacement::at_origin()],
            },
            StepAssemblyChild {
                node: std::sync::Arc::new(sub_cluster),
                placements: vec![OccurrencePlacement {
                    x: 8.0,
                    y: 0.0,
                    z: 2.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                }],
            },
        ],
    };
    let nested_3 = StepNestedAssembly {
        name: "synth_nested_three_level".to_owned(),
        unit: Unit::Millimetre,
        children: vec![StepAssemblyChild {
            node: std::sync::Arc::new(module_sub),
            placements: vec![
                OccurrencePlacement {
                    x: 60.0,
                    y: 0.0,
                    z: 0.0,
                    spin: 0.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
                OccurrencePlacement {
                    x: 0.0,
                    y: 60.0,
                    z: 5.0,
                    spin: 90.0,
                    tilt: 0.0,
                    roll: 0.0,
                },
            ],
        }],
    };
    let p52 = out_dir.join("52_asm_nested_three_level.step");
    write_step_nested_assembly(&p52, &nested_3)
        .map_err(|e| format!("write_step_nested_assembly(52): {e}"))?;
    written_paths.push(p52);

    Ok(written_paths)
}

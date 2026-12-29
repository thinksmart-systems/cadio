use super::*;

#[test]
fn primitives_box_cylinder_cone_sphere_torus_and_revolve_match_closed_forms() {
    // 1. Box (`box_`, `box_on`, `box_named`, `box_on_named`)
    let box_body = Part::new("box_p")
        .box_named("b", "Block", 20.0, 12.0, 3.0, 5.0)
        .body()
        .expect("box builds");
    verify_solid_analytical(
        &box_body,
        "box",
        ExpectedMass {
            volume: 20.0 * 12.0 * 8.0,
            area: 2.0 * (20.0 * 12.0 + 20.0 * 8.0 + 12.0 * 8.0),
            centroid: [0.0, 0.0, 1.0],
            bbox_min: [-10.0, -6.0, -3.0],
            bbox_max: [10.0, 6.0, 5.0],
            vol_tol: 1e-6,
            area_tol: 1e-6,
            pos_tol: 1e-6,
        },
    );

    let box_xz = Part::new("box_xz")
        .box_on_named("b", "xz", "XZ Block", 10.0, 6.0, 2.0, 4.0)
        .body()
        .expect("box_on_named builds");
    validate(&box_xz).expect("box_xz validates");
    assert_complete_pcurves(&box_xz, "box_xz");
    assert!((volume(&box_xz) - 10.0 * 6.0 * 6.0).abs() < 1e-6);

    // 2. Cylinder (`cylinder`, `cylinder_named`)
    let r = 6.0;
    let h = 14.0;
    let cyl_body = Part::new("cyl_p")
        .cylinder_named("c", "Pin", r, h)
        .body()
        .expect("cylinder builds");
    verify_solid_analytical(
        &cyl_body,
        "cylinder",
        ExpectedMass {
            volume: PI * r * r * h,
            area: 2.0 * PI * r * r + 2.0 * PI * r * h,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-r, -r, -h * 0.5],
            bbox_max: [r, r, h * 0.5],
            vol_tol: 1e-4,
            area_tol: 1e-4,
            pos_tol: 0.15,
        },
    );

    // 3. Cone frustum via `revolve` (outer != top) & `revolve_about`
    let (r_in, r_bot, r_top, cone_h) = (2.0, 8.0, 4.0, 10.0);
    let cone_frustum = Part::new("cone_p")
        .revolve_named("frustum", "Cone Frustum", r_in, r_bot, r_top, cone_h)
        .body()
        .expect("conical frustum builds");
    let slant = ((r_bot - r_top).powi(2) + cone_h.powi(2)).sqrt();
    let expected_frustum_vol =
        PI * cone_h * ((r_bot * r_bot + r_bot * r_top + r_top * r_top) / 3.0 - r_in * r_in);
    let expected_frustum_area = PI * (r_bot * r_bot - r_in * r_in)
        + PI * (r_top * r_top - r_in * r_in)
        + 2.0 * PI * r_in * cone_h
        + PI * (r_bot + r_top) * slant;
    // Centroid along Z: int z dV / V
    let z_outer = cone_h * (r_bot * r_bot + 2.0 * r_bot * r_top + 3.0 * r_top * r_top)
        / (4.0 * (r_bot * r_bot + r_bot * r_top + r_top * r_top));
    let v_outer = PI * cone_h * (r_bot * r_bot + r_bot * r_top + r_top * r_top) / 3.0;
    let v_inner = PI * r_in * r_in * cone_h;
    let z_frustum = (v_outer * z_outer - v_inner * (cone_h * 0.5)) / expected_frustum_vol;
    verify_solid_analytical(
        &cone_frustum,
        "cone_frustum",
        ExpectedMass {
            volume: expected_frustum_vol,
            area: expected_frustum_area,
            centroid: [0.0, 0.0, z_frustum],
            bbox_min: [-r_bot, -r_bot, 0.0],
            bbox_max: [r_bot, r_bot, cone_h],
            vol_tol: 1e-3,
            area_tol: 1e-3,
            pos_tol: 0.2,
        },
    );

    // 3b. Solid torus primitive via `Part::torus` and its Rust DSL evaluation
    let torus_prim = Part::new("torus_solid")
        .torus_named("ring", "Ring Torus", 12.0, 2.5)
        .body()
        .expect("torus primitive builds");
    verify_solid_analytical(
        &torus_prim,
        "torus_primitive",
        ExpectedMass {
            volume: 2.0 * PI * PI * 12.0 * 2.5 * 2.5,
            area: 4.0 * PI * PI * 12.0 * 2.5,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-14.5, -14.5, -2.5],
            bbox_max: [14.5, 14.5, 2.5],
            vol_tol: 1e-6,
            area_tol: 1e-6,
            pos_tol: 1e-6,
        },
    );
    let torus_dsl_src = r#"
use cadio_design::Part;
pub fn ring_part() -> Part {
    Part::new("ring_part")
        .torus("ring", 7.0, 2.5)
}
"#;
    let torus_dsl = eval_rust_dsl(torus_dsl_src).expect("Part::torus DSL evaluates");
    assert_eq!(torus_dsl.document.program[0].command, "doc.torus");
    let lifted_torus = lift_document(&torus_dsl.document);
    assert!(
        lifted_torus.is_complete(),
        "unlifted: {:?}",
        lifted_torus.unlifted
    );
    assert!(
        lifted_torus.source.contains(".torus("),
        "{}",
        lifted_torus.source
    );
    let torus_dsl_body = torus_dsl.parts[0].body().expect("DSL torus builds");
    verify_solid_analytical(
        &torus_dsl_body,
        "torus_dsl",
        ExpectedMass {
            volume: 2.0 * PI * PI * 7.0 * 2.5 * 2.5,
            area: 4.0 * PI * PI * 7.0 * 2.5,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-9.5, -9.5, -2.5],
            bbox_max: [9.5, 9.5, 2.5],
            vol_tol: 1e-6,
            area_tol: 1e-6,
            pos_tol: 1e-6,
        },
    );
    let spindle = Part::new("spindle").torus("bad", 2.0, 5.0);
    assert!(
        spindle.body().is_err(),
        "a spindle torus is refused, not approximated"
    );

    let rev_x = Part::new("rev_x")
        .revolve_about("rx", "x", 360.0, 3.0, 7.0, 7.0, 6.0, Some("Collar"))
        .body()
        .expect("revolve_about x builds");
    validate(&rev_x).expect("rev_x validates");
    assert_complete_pcurves(&rev_x, "rev_x");
    assert!((volume(&rev_x) - PI * (49.0 - 9.0) * 6.0).abs() < 1e-3);

    // 4. Spherical zone (`SurfaceDef::Sphere`) via `ReplaceFace` on a cylinder's side face
    // Cylinder r=8, h=12 (z in [-6, 6]). Replace cylindrical side face with sphere R=10 centred at origin:
    // both caps at z=±6 are planes meeting the sphere in circles of radius sqrt(10^2 - 6^2) = 8.
    // Spherical zone volume: pi * h * (3*r1^2 + 3*r2^2 + h^2) / 6 = pi * 12 * (192 + 192 + 144) / 6 = 1056 * pi.
    // Area: 2*pi*R*h + 2*pi*r_rim^2 = 240*pi + 128*pi = 368 * pi.
    let cyl_base = Part::new("zone").cylinder("c", 8.0, 12.0).body().unwrap();
    let side_idx = cyl_base
        .shells
        .iter()
        .flat_map(|s| s.faces.iter())
        .enumerate()
        .find(|(_, f)| {
            matches!(
                cyl_base.surface(f.surface),
                Some(SurfaceDef::Cylinder { .. })
            )
        })
        .map(|(i, _)| i as u64)
        .expect("cylinder side face");
    let sphere_zone_part = Part::new("zone")
        .cylinder("c", 8.0, 12.0)
        .feature(
            "sph",
            Command::ReplaceFace(ReplaceFaceParams {
                id: "zone/c".to_owned(),
                face: side_idx,
                surface: ReplaceSurface::Sphere {
                    centre: [0.0, 0.0, 0.0],
                    radius: 10.0,
                },
                sense: Sense::Forward,
                name: Some("Spherical Zone".to_owned()),
            }),
        )
        .expect("replace_face sphere");
    let sphere_zone_body = sphere_zone_part.body().expect("spherical zone builds");
    assert!(
        sphere_zone_body
            .surfaces
            .iter()
            .any(|s| matches!(s, SurfaceDef::Sphere { .. })),
        "must contain analytic Sphere surface"
    );
    let expected_zone_vol = PI * 12.0 * (3.0 * 64.0 + 3.0 * 64.0 + 144.0) / 6.0;
    let expected_zone_area = 2.0 * PI * 10.0 * 12.0 + 2.0 * PI * 64.0;
    verify_solid_analytical(
        &sphere_zone_body,
        "sphere_zone",
        ExpectedMass {
            volume: expected_zone_vol,
            area: expected_zone_area,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-10.0, -10.0, -6.0],
            bbox_max: [10.0, 10.0, 6.0],
            vol_tol: 0.5,
            area_tol: 0.5,
            pos_tol: 0.25,
        },
    );

    // Also verify analytic `ReplaceSurface::Cone` on cylinder side face (z in [-5, 5],
    // apex=(0,0,15), axis=(0,0,-1), slope=0.5 -> r_bot=10 at z=-5, r_top=5 at z=+5).
    let cone_zone_body = Part::new("cone_rf")
        .cylinder("c", 5.0, 10.0)
        .feature(
            "cn",
            Command::ReplaceFace(ReplaceFaceParams {
                id: "cone_rf/c".to_owned(),
                face: side_idx,
                surface: ReplaceSurface::Cone {
                    apex: [0.0, 0.0, 15.0],
                    axis: [0.0, 0.0, -1.0],
                    slope: 0.5,
                },
                sense: Sense::Forward,
                name: Some("Cone Side".to_owned()),
            }),
        )
        .expect("replace_face cone")
        .body()
        .expect("cone replace_face builds");
    assert!(
        cone_zone_body
            .surfaces
            .iter()
            .any(|s| matches!(s, SurfaceDef::Cone { .. })),
        "must contain analytic Cone surface"
    );
    validate(&cone_zone_body).expect("cone_zone validates");
    assert_complete_pcurves(&cone_zone_body, "cone_zone");
    let _ = mesh_aabb(&cone_zone_body, "cone_zone");
    let expected_cone_rf_vol = PI * 10.0 * (100.0 + 50.0 + 25.0) / 3.0;
    assert!((volume(&cone_zone_body) - expected_cone_rf_vol).abs() < 1e-2);

    // 5. Torus via closed circular `SweepCurve::Circle` sweep of a 4-arc circular Sketch
    let major = 12.0_f64;
    let minor = 2.5_f64;
    let d = minor * FRAC_1_SQRT_2;
    let torus_src = format!(
        r#"
use cadio_design::{{Part, Plane, Sketch, SweepCurve}};
pub fn torus_part() -> Part {{
    Part::new("torus_p")
        .sketch(
            "tube",
            Sketch::on(Plane::XY)
                .closed_loop([
                    [{minor}, 0.0],
                    [0.0, {minor}],
                    [-{minor}, 0.0],
                    [0.0, -{minor}],
                ])
                .arc(0, [{d}, {d}])
                .arc(1, [-{d}, {d}])
                .arc(2, [-{d}, -{d}])
                .arc(3, [{d}, -{d}])
                .extrude(0.5, 0.5),
        )
        .sweep(
            "ring",
            "tube",
            SweepCurve::Circle {{
                centre: [0.0, 0.0, 0.0],
                normal: [0.0, 0.0, 1.0],
                radius: {major},
            }},
        )
}}
"#
    );
    let torus_eval = eval_rust_dsl(&torus_src).expect("torus DSL evaluates");
    let torus_body = torus_eval.parts[0].body().expect("torus builds");
    verify_solid_analytical(
        &torus_body,
        "torus",
        ExpectedMass {
            volume: 2.0 * PI * PI * major * minor * minor,
            area: 4.0 * PI * PI * major * minor,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-(major + minor), -(major + minor), -minor],
            bbox_max: [major + minor, major + minor, minor],
            vol_tol: 0.5,
            area_tol: 1.0,
            pos_tol: 0.25,
        },
    );
}

#[test]
fn extrude_sketch_sweep_and_loft_match_closed_forms() {
    // 1. Typed `Profile::from_points(...).close().extrude(...)` and `Circle::of(...).extrude(...)`
    let closed_prof = Profile::from_points([[0.0, 0.0], [10.0, 0.0], [10.0, 6.0], [0.0, 6.0]])
        .close()
        .expect("closed");
    let plate = closed_prof.extrude(mm(4.0));
    assert_eq!(plate.thickness(), 4.0);
    assert_eq!(plate.points().len(), 4);

    let cyl = Circle::of(mm(3.0)).extrude(mm(8.0));
    assert_eq!(cyl.radius(), 3.0);
    assert_eq!(cyl.height(), 8.0);

    // 2. `Sketch` with arcs, inner hole, and constraints, extruded symmetrically
    let sk_part = Part::new("sk_p")
        .sketch(
            "frame",
            Sketch::on(Plane::XY)
                .named("Frame")
                .closed_loop([[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]])
                .hole([[10.0, 5.0], [10.0, 15.0], [20.0, 15.0], [20.0, 5.0]])
                .constrain(|c| {
                    c.fixed(0, 0.0, 0.0)
                        .horizontal(0)
                        .vertical(1)
                        .distance(0, 1, 30.0);
                })
                .extrude_symmetric(6.0),
        )
        .body()
        .expect("holed sketch builds");
    verify_solid_analytical(
        &sk_part,
        "sketch_holed",
        ExpectedMass {
            volume: (30.0 * 20.0 - 10.0 * 10.0) * 6.0,
            area: 2.0 * (30.0 * 20.0 - 10.0 * 10.0) + (2.0 * (30.0 + 20.0) + 4.0 * 10.0) * 6.0,
            centroid: [15.0, 10.0, 0.0],
            bbox_min: [0.0, 0.0, -3.0],
            bbox_max: [30.0, 20.0, 3.0],
            vol_tol: 1e-4,
            area_tol: 1e-4,
            pos_tol: 1e-4,
        },
    );

    // 3. `Sweep` with `SweepCurve::Line` + `SweepOptions` (twist + end_scale)
    // Slice integral: V = A_0 * L * (1 + e + e^2) / 3
    let r = 1.0_f64;
    let d = r * FRAC_1_SQRT_2;
    let end_scale = 0.5_f64;
    let sweep_len = 15.0_f64;
    let area_0 = 36.0 - (4.0 - PI) * r * r; // 6x6 rounded square with corner r=1
    let swept_body = Part::new("sweep_p")
        .sketch(
            "prof",
            Sketch::on(Plane::XY)
                .closed_loop([
                    [-2.0, -3.0],
                    [2.0, -3.0],
                    [3.0, -2.0],
                    [3.0, 2.0],
                    [2.0, 3.0],
                    [-2.0, 3.0],
                    [-3.0, 2.0],
                    [-3.0, -2.0],
                ])
                .arc(1, [2.0 + d, -2.0 - d])
                .arc(3, [2.0 + d, 2.0 + d])
                .arc(5, [-2.0 - d, 2.0 + d])
                .arc(7, [-2.0 - d, -2.0 - d])
                .extrude(0.5, 0.5),
        )
        .sweep_with(
            "sw",
            "prof",
            SweepCurve::Line {
                start: [0.0, 0.0, 0.0],
                end: [0.0, 0.0, sweep_len],
            },
            SweepOptions::new()
                .twist_radians(TAU / 8.0)
                .end_scale(end_scale),
        )
        .body()
        .expect("swept body builds");
    validate(&swept_body).expect("sweep validates");
    assert_complete_pcurves(&swept_body, "sweep_line");
    let _ = mesh_aabb(&swept_body, "sweep_line");
    let expected_sweep_vol = area_0 * sweep_len * (1.0 + end_scale + end_scale * end_scale) / 3.0;
    assert!(
        (volume(&swept_body) - expected_sweep_vol).abs() < 0.5,
        "sweep vol {} != {}",
        volume(&swept_body),
        expected_sweep_vol
    );

    // 3b. Circular profile swept along a 3D curved NURBS spine: a bent pipe.
    for pipe_r in [1.0, 1.5] {
        let pipe_d = pipe_r * FRAC_1_SQRT_2;
        let pipe_src = format!(
            r#"
use cadio_design::{{Part, Plane, Sketch, SweepCurve}};
pub fn bent_pipe() -> Part {{
    Part::new("bent_pipe")
        .sketch(
            "tube",
            Sketch::on(Plane::XY)
                .closed_loop([
                    [{pipe_r}, 0.0],
                    [0.0, {pipe_r}],
                    [-{pipe_r}, 0.0],
                    [0.0, -{pipe_r}],
                ])
                .arc(0, [{pipe_d}, {pipe_d}])
                .arc(1, [-{pipe_d}, {pipe_d}])
                .arc(2, [-{pipe_d}, -{pipe_d}])
                .arc(3, [{pipe_d}, -{pipe_d}])
                .extrude(0.5, 0.5),
        )
        .sweep(
            "bent",
            "tube",
            SweepCurve::Nurbs {{
                degree: 2,
                control: vec![
                    [0.0, 0.0, 0.0],
                    [10.0, 0.0, 5.0],
                    [20.0, 4.0, 10.0],
                ],
                weights: vec![1.0, 1.0, 1.0],
                knots: vec![0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            }},
        )
}}
"#
        );
        let pipe_eval = eval_rust_dsl(&pipe_src).expect("curved pipe DSL evaluates");
        let pipe = pipe_eval.parts[0].body().expect("curved pipe builds");
        validate(&pipe).expect("curved pipe validates");
        assert_complete_pcurves(&pipe, "curved_pipe");
        let pipe_mesh = tessellate(&pipe, pipe.tolerance).expect("tessellate curved pipe");
        assert!(is_closed(&pipe_mesh), "curved pipe mesh is watertight");
        assert!(volume(&pipe) > 0.0, "curved pipe encloses a solid");
    }

    // 4. `Loft` across two square sections (frustum)
    let loft_h = 12.0;
    let (s1, s2) = (10.0_f64, 6.0_f64);
    let loft_body = Part::new("loft_p")
        .datum_plane("top_dp", "xy", loft_h)
        .loft_named(
            "lf",
            "Tapered Duct",
            [
                LoftSection::points([[-5.0, -5.0], [5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]]),
                LoftSection::points([[-3.0, -3.0], [3.0, -3.0], [3.0, 3.0], [-3.0, 3.0]])
                    .on("top_dp"),
            ],
        )
        .body()
        .expect("loft builds");
    let a1 = s1 * s1;
    let a2 = s2 * s2;
    let expected_loft_vol = loft_h * (a1 + (a1 * a2).sqrt() + a2) / 3.0;
    let z_loft =
        loft_h * (a1 + 2.0 * (a1 * a2).sqrt() + 3.0 * a2) / (4.0 * (a1 + (a1 * a2).sqrt() + a2));
    let slant_l = (((s1 - s2) * 0.5).powi(2) + loft_h.powi(2)).sqrt();
    let expected_loft_area = a1 + a2 + 4.0 * 0.5 * (s1 + s2) * slant_l;
    verify_solid_analytical(
        &loft_body,
        "loft",
        ExpectedMass {
            volume: expected_loft_vol,
            area: expected_loft_area,
            centroid: [0.0, 0.0, z_loft],
            bbox_min: [-5.0, -5.0, 0.0],
            bbox_max: [5.0, 5.0, loft_h],
            vol_tol: 1e-2,
            area_tol: 0.2,
            pos_tol: 0.1,
        },
    );
}

#[test]
fn pocket_cut_hole_at_chamfer_fillet_variable_shell_and_draft_match_closed_forms() {
    // 1. Pocket (blind cut) + `cut_hole_at`
    // Base box: 40 x 30 x 10 (z in [-5, 5])
    // Blind pocket at x in [-16, -4], y in [-5, 5], z in [1, 5] (depth 4)
    // Through hole at (10, 0) radius 3
    let pocket_hole = Part::new("pocket_hole")
        .box_("base", 40.0, 30.0, 5.0, 5.0)
        .cut_hole_at("bore", "base", 10.0, 0.0, 3.0)
        .sketch(
            "pocket_tool",
            Sketch::on(Plane::XY)
                .at(3.0)
                .closed_loop([[-16.0, -5.0], [-4.0, -5.0], [-4.0, 5.0], [-16.0, 5.0]])
                .extrude(2.0, 3.0),
        )
        .subtract("with_pocket", "bore", "pocket_tool")
        .body()
        .expect("pocket + cut_hole_at builds");
    let v_base = 40.0 * 30.0 * 10.0;
    let v_pocket = 12.0 * 10.0 * 4.0;
    let v_hole = PI * 9.0 * 10.0;
    let expected_v = v_base - v_pocket - v_hole;
    let expected_cx = (-v_pocket * (-10.0) - v_hole * 10.0) / expected_v;
    let expected_cz = (-v_pocket * 3.0) / expected_v;
    let a_base = 2.0 * (40.0 * 30.0 + 40.0 * 10.0 + 30.0 * 10.0);
    let expected_a = a_base + 2.0 * (12.0 + 10.0) * 4.0 - 2.0 * PI * 9.0 + 2.0 * PI * 3.0 * 10.0;
    verify_solid_analytical(
        &pocket_hole,
        "pocket_and_cut_hole_at",
        ExpectedMass {
            volume: expected_v,
            area: expected_a,
            centroid: [expected_cx, 0.0, expected_cz],
            bbox_min: [-20.0, -15.0, -5.0],
            bbox_max: [20.0, 15.0, 5.0],
            vol_tol: 1e-2,
            area_tol: 1e-2,
            pos_tol: 0.15,
        },
    );

    // 2. `chamfer` on one edge of 20x20x10 box -> exact volume V_box - 0.5 * d^2 * L
    let d_ch = 2.0;
    let chamfer_body = Part::new("ch_p")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .chamfer("ch", "b", [0], d_ch)
        .body()
        .expect("chamfer builds");
    validate(&chamfer_body).expect("chamfer validates");
    assert_complete_pcurves(&chamfer_body, "chamfer");
    let _ = mesh_aabb(&chamfer_body, "chamfer");
    // Edge 0 on box is a vertical or horizontal edge of length 10 or 20.
    let v_ch = volume(&chamfer_body);
    let delta_ch = 4000.0 - v_ch;
    assert!(
        (delta_ch - 0.5 * d_ch * d_ch * 10.0).abs() < 1e-3
            || (delta_ch - 0.5 * d_ch * d_ch * 20.0).abs() < 1e-3,
        "unexpected chamfer delta {delta_ch}"
    );

    // 3. `fillet` (vertical edges of box) -> exact volume & area
    let r_f = 3.0;
    let fillet_body = Part::new("fillet_p")
        .box_("b", 20.0, 16.0, 4.0, 4.0)
        .fillet("fl", "b", r_f)
        .body()
        .expect("fillet builds");
    let v_fl = (20.0 * 16.0 - (4.0 - PI) * r_f * r_f) * 8.0;
    let a_fl = 2.0 * (20.0 * 16.0 - (4.0 - PI) * r_f * r_f)
        + (2.0 * (20.0 - 2.0 * r_f + 16.0 - 2.0 * r_f) + 2.0 * PI * r_f) * 8.0;
    verify_solid_analytical(
        &fillet_body,
        "fillet_vertical",
        ExpectedMass {
            volume: v_fl,
            area: a_fl,
            centroid: [0.0, 0.0, 0.0],
            bbox_min: [-10.0, -8.0, -4.0],
            bbox_max: [10.0, 8.0, 4.0],
            vol_tol: 1e-2,
            area_tol: 1e-2,
            pos_tol: 0.15,
        },
    );

    // 4. `fillet_variable`
    let var_fillet = Part::new("vf_p")
        .box_("b", 20.0, 20.0, 5.0, 5.0)
        .fillet_variable("fv", "b", 0, 1.0, 2.5)
        .body()
        .expect("fillet_variable builds");
    validate(&var_fillet).expect("var_fillet validates");
    assert_complete_pcurves(&var_fillet, "fillet_variable");
    let _ = mesh_aabb(&var_fillet, "fillet_variable");
    assert!(volume(&var_fillet) < 4000.0 && volume(&var_fillet) > 3900.0);

    // 5. `shell` (open top) -> exact hollow box volume & area
    let (sw, sh, st, wall) = (30.0, 20.0, 12.0, 2.0);
    let shell_body = Part::new("shell_p")
        .box_("b", sw, sh, 6.0, 6.0)
        .shell("sh", "b", wall, "top")
        .body()
        .expect("shell builds");
    let iw = sw - 2.0 * wall;
    let ih = sh - 2.0 * wall;
    let it = st - wall;
    let v_shell = sw * sh * st - iw * ih * it;
    let a_shell = 2.0 * (sw * sh + sw * st + sh * st) - iw * ih + iw * ih + 2.0 * (iw + ih) * it;
    verify_solid_analytical(
        &shell_body,
        "shell",
        ExpectedMass {
            volume: v_shell,
            area: a_shell,
            centroid: [
                0.0,
                0.0,
                (sw * sh * st * 0.0 - iw * ih * it * (wall * 0.5)) / v_shell,
            ],
            bbox_min: [-15.0, -10.0, -6.0],
            bbox_max: [15.0, 10.0, 6.0],
            vol_tol: 1e-3,
            area_tol: 1e-3,
            pos_tol: 1e-3,
        },
    );

    // 6. `draft` on 4 side faces of box -> exact truncated pyramid frustum volume
    let draft_angle_deg = 5.0_f64;
    let h_dr = 10.0_f64;
    let w_dr = 20.0_f64;
    let draft_body = Part::new("draft_p")
        .datum_plane("base_dp", "xy", 0.0)
        .box_("b", w_dr, w_dr, 0.05, h_dr)
        .draft(
            "dr",
            "b",
            [0, 1, 2, 3],
            "base_dp",
            [0.0, 0.0, 1.0],
            draft_angle_deg,
        )
        .body()
        .expect("draft builds");
    validate(&draft_body).expect("draft validates");
    assert_complete_pcurves(&draft_body, "draft");
    let _ = mesh_aabb(&draft_body, "draft");
    let total_h = h_dr + 0.05;
    let tan_a = draft_angle_deg.to_radians().tan();
    let s_bot = w_dr + 2.0 * 0.05 * tan_a;
    let s_top = w_dr - 2.0 * h_dr * tan_a;
    let (a_bot, a_top) = (s_bot * s_bot, s_top * s_top);
    let expected_draft_vol = total_h * (a_bot + (a_bot * a_top).sqrt() + a_top) / 3.0;
    assert!(
        (volume(&draft_body) - expected_draft_vol).abs() < 1.0,
        "draft vol {} != {}",
        volume(&draft_body),
        expected_draft_vol
    );
}

#[test]
fn booleans_mirror_patterns_placement_datums_and_heal_work_end_to_end() {
    // 1. Boolean union (fuse), subtract (cut), intersect (common) with analytical mass check
    // Box A: [-10, 10] x [-10, 10] x [-5, 5] (V = 4000)
    // Box B: [0, 20] x [-5, 5] x [-3, 3] (via Sketch, V = 1200; overlap [0, 10] x [-5, 5] x [-3, 3], V_ov = 600)
    let make_ab = |name: &str| {
        Part::new(name).box_("a", 20.0, 20.0, 5.0, 5.0).sketch(
            "b",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, -5.0], [20.0, -5.0], [20.0, 5.0], [0.0, 5.0]])
                .extrude(3.0, 3.0),
        )
    };
    let fuse_b = make_ab("u_p").union("u", "a", "b").body().expect("union");
    validate(&fuse_b).expect("union validates");
    assert_complete_pcurves(&fuse_b, "union");
    assert!((volume(&fuse_b) - 4600.0).abs() < 1e-3);

    let cut_b = make_ab("c_p").subtract("c", "a", "b").body().expect("cut");
    validate(&cut_b).expect("cut validates");
    assert_complete_pcurves(&cut_b, "cut");
    assert!((volume(&cut_b) - 3400.0).abs() < 1e-3);

    let common_b = make_ab("i_p")
        .intersect("i", "a", "b")
        .body()
        .expect("common");
    verify_solid_analytical(
        &common_b,
        "common",
        ExpectedMass {
            volume: 600.0,
            area: 2.0 * (10.0 * 10.0 + 10.0 * 6.0 + 10.0 * 6.0),
            centroid: [5.0, 0.0, 0.0],
            bbox_min: [0.0, -5.0, -3.0],
            bbox_max: [10.0, 5.0, 3.0],
            vol_tol: 1e-3,
            area_tol: 1e-3,
            pos_tol: 1e-3,
        },
    );

    // 2. Mirror + Heal + Placement
    let mirrored_base = Part::new("mh")
        .box_("b", 20.0, 10.0, 2.0, 4.0)
        .cut_hole_at("h", "b", 4.0, 1.0, 1.5)
        .mirror_on("m", "h", "yz")
        .heal("hl", "m", 1e-3, 1e-6, true, true);
    let healed_only = mirrored_base.body().expect("mirror + heal builds");
    validate(&healed_only).expect("healed_only validates");
    assert_complete_pcurves(&healed_only, "healed_only");
    let mut mirrored_healed = mirrored_base
        .placed(Placement::at(mm(10.0), mm(20.0), mm(30.0)).turned(90.0))
        .body()
        .expect("mirror + heal + placed builds");
    cadio_kernel::pcurve::fill_pcurves(&mut mirrored_healed);
    let orig_vol = 20.0 * 10.0 * 6.0 - PI * 1.5 * 1.5 * 6.0;
    validate(&mirrored_healed).expect("mirrored_healed validates");
    assert_complete_pcurves(&mirrored_healed, "mirrored_healed");
    let _ = mesh_aabb(&mirrored_healed, "mirrored_healed");
    assert!((volume(&mirrored_healed) - orig_vol).abs() < 1e-2);
    // Original centroid of `h`: x_c = -v_hole * 4.0 / orig_vol, y_c = -v_hole * 1.0 / orig_vol, z_c = 1.0
    // After YZ mirror (x -> -x), x_c' = -x_c, y_c' = y_c, z_c' = 1.0.
    // After turned(90) + translate(10, 20, 30): (x, y, z) -> (10 - y_c', 20 + x_c', 30 + z_c').
    let v_hole = PI * 1.5 * 1.5 * 6.0;
    let xc_m = v_hole * 4.0 / orig_vol;
    let yc_m = -v_hole * 1.0 / orig_vol;
    let c_mh = centroid(&mirrored_healed).expect("centroid");
    assert!(
        c_mh.distance(Point3::new(10.0 - yc_m, 20.0 + xc_m, 31.0)) < 0.1,
        "mirrored+placed centroid {c_mh:?}"
    );

    // 3. Datums (`datum_plane`, `datum_plane_frame`, `datum_axis`, `datum_axis_on`, `Sketch::on_datum`)
    let datum_body = Part::new("datums")
        .datum_plane_named("dp", "offset_xy", "xy", 10.0)
        .datum_plane_frame(
            "dp_f",
            cadio_model::Plane::new(
                Point3::new(0.0, 0.0, 2.0),
                Vector3::new(0.0, 0.0, 1.0),
                Vector3::new(1.0, 0.0, 0.0),
            ),
        )
        .datum_axis("ax", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .datum_axis_named("ax_n", "z_axis", [0.0, 0.0, 0.0], [0.0, 0.0, 1.0])
        .datum_axis_on("ax_from", "offset_xy")
        .box_on("b1", "offset_xy", 10.0, 10.0, 2.0, 2.0)
        .sketch(
            "sk",
            Sketch::on_datum("offset_xy")
                .closed_loop([[-2.0, -2.0], [2.0, -2.0], [2.0, 2.0], [-2.0, 2.0]])
                .extrude(2.0, 6.0),
        )
        .union("u", "b1", "sk")
        .body()
        .expect("datums build");
    validate(&datum_body).expect("datum_body validates");
    assert_complete_pcurves(&datum_body, "datum_body");
    let datum_aabb = mesh_aabb(&datum_body, "datum_body");
    assert!((datum_aabb.min.z - 8.0).abs() < 1e-4);
    assert!((datum_aabb.max.z - 16.0).abs() < 1e-4);
    assert!((volume(&datum_body) - (10.0 * 10.0 * 4.0 + 4.0 * 4.0 * 4.0)).abs() < 1e-3);

    // 4. `linear_pattern` & `circular_pattern` via Rust DSL evaluation and lifting
    let pattern_src = r#"
use cadio_design::{Assembly, Part, Placement, mm};

pub fn peg() -> Part {
    Part::new("peg").cylinder("pin", 2.0, 8.0)
}

pub fn array() -> Result<Assembly, String> {
    let mut asm = Assembly::new("array");
    asm = asm.pattern_linear("peg", Placement::origin(), [1.0, 0.0, 0.0], 3, 15.0, 1)?;
    asm = asm.pattern_circular(
        "peg",
        Placement::at(mm(20.0), mm(0.0), mm(10.0)),
        [0.0, 0.0, 10.0],
        [0.0, 0.0, 1.0],
        4,
        360.0,
        2,
    )?;
    Ok(asm)
}
"#;
    let eval = eval_rust_dsl(pattern_src).expect("patterns evaluate");
    assert_eq!(eval.assemblies[0].occurrences().len(), 7);
    assert_eq!(eval.assemblies[0].bom().unwrap()[0].quantity, 11);
    let lifted = lift_document(&eval.document);
    assert!(lifted.is_complete(), "unlifted: {:?}", lifted.unlifted);
}

#[test]
fn multibody_subparts_rules_units_intervals_and_configurations() {
    // 1. Units & Intervals
    let len_mm: Length<Millimetre> = inches(1.0).to();
    assert!(len_mm.is_close(mm(25.4), 1e-12));
    assert!((centimetres(2.5).millimetres() - 25.0).abs() < 1e-12);
    assert!((metres(0.05).millimetres() - 50.0).abs() < 1e-12);

    const BUDGET: Interval = Interval::new(1.50, 0.05).plus(Interval::new(2.00, 0.05));
    const _: () = assert!(BUDGET.within(3.60));
    assert!(BUDGET.overlaps(Interval::new(3.55, 0.02)));

    // 2. Multi-body composition, nested subassemblies, mates, fits, and `rules!`
    let base_part = Part::new("base")
        .box_("plate", 40.0, 40.0, 2.0, 2.0)
        .rules_applied();

    let cap_part = Part::new("cap")
        .box_("lid", 20.0, 20.0, 1.5, 1.5)
        .rule(Rule::MinWall(mm(2.0)));

    let sub = Assembly::new("sub_clamp")
        .place("cap", Placement::at(mm(0.0), mm(0.0), mm(3.5)), 1)
        .expect("place cap");

    let top = Assembly::new("product")
        .place("base", Placement::origin(), 1)
        .expect("place base")
        .place("sub_clamp", Placement::at(mm(5.0), mm(0.0), mm(0.0)), 1)
        .expect("place sub_clamp")
        .fit("base", "cap", mm(0.0), mm(0.5))
        .expect("fit")
        .mate(
            "m_fasten",
            TopologyAnchor::new(
                "product/base#1",
                [0.0, 0.0, 2.0],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "top",
            ),
            TopologyAnchor::new(
                "product/sub_clamp/cap#1",
                [0.0, 0.0, -1.5],
                [0.0, 0.0, 1.0],
                [1.0, 0.0, 0.0],
                "bot",
            ),
            MateKind::Fastened {
                offset: [5.0, 0.0, 0.0],
                angles: [0.0, 0.0, 0.0],
            },
        )
        .expect("mate");

    let leaves = Assembly::try_leaves(&[sub.clone(), top.clone()]).expect("solve leaves");
    assert_eq!(leaves.len(), 2);
    assert_eq!(leaves[1].id, "product/sub_clamp/cap#1");
    assert_eq!(leaves[1].placement.offset(), [5.0, 0.0, 3.5]);

    let manifest = Manifest::parse("[project]\nname = \"clamp\"\nunits = \"mm\"\n").unwrap();
    let parts = [base_part, cap_part];
    let doc = emit_with_assemblies(&parts, &[sub.clone(), top.clone()], &manifest).unwrap();
    assert!(doc.program.iter().any(|r| r.command == "doc.occurrence"));
    assert!(doc.program.iter().any(|r| r.command == "doc.mate"));

    let mut bodies = BTreeMap::new();
    bodies.insert("base".to_owned(), parts[0].body().unwrap());
    bodies.insert("cap".to_owned(), parts[1].body().unwrap());
    let report = check_with_assembly(
        &parts,
        &bodies,
        &[],
        &Context::from_manifest(&manifest),
        &[sub, top],
    );
    assert_eq!(report.status(), Status::Passed, "{:?}", report.findings);

    let checked = Checked::new(
        &parts,
        &bodies,
        &report,
        &manifest.fail_on,
        Unit::Millimetre,
    )
    .expect("checked passes");
    assert_eq!(checked.parts().count(), 2);

    // 3. Multi-SKU Configurations + atomic `export_configurations`
    let sku_source = r#"
use cadio_design::{Part, Rule, mm};

pub fn block() -> Part {
    let w = 20.0;
    let t = 4.0;
    Part::new("block")
        .box_("body", w, 20.0, t * 0.5, t * 0.5)
        .rule(Rule::MinWall(mm(2.0)))
        .rule(Rule::Mass {
            max_grams: 10.0,
            density: Some(0.002),
        })
}
"#;
    let pass_manifest = Manifest::parse(
        r#"
[project]
name = "sku_test"
units = "mm"

[export]
formats = ["step", "3mf"]

[configurations.std]
w = 20.0
t = 4.0

[configurations.slim]
w = 15.0
t = 3.0
"#,
    )
    .unwrap();
    let outcomes = evaluate_configurations(sku_source, &pass_manifest, &[]).expect("eval configs");
    assert_eq!(outcomes.len(), 2);
    assert!(outcomes.iter().all(|o| o.passed));

    let out_dir = std::env::temp_dir().join(format!("cadio-matrix-sku-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out_dir);
    let exported =
        export_configurations(sku_source, &pass_manifest, &[], &out_dir).expect("export configs");
    assert_eq!(exported.len(), 2);
    assert!(out_dir.join("std/block.step").is_file());
    assert!(out_dir.join("slim/block.3mf").is_file());
    let _ = std::fs::remove_dir_all(&out_dir);

    // Failing SKU must refuse atomically without creating output files.
    let fail_manifest = Manifest::parse(
        r#"
[project]
name = "sku_fail"
units = "mm"

[check]
fail_on = ["rule_fail"]

[export]
formats = ["step"]

[configurations.ok_sku]
w = 20.0
t = 4.0

[configurations.too_thin]
w = 20.0
t = 1.0
"#,
    )
    .unwrap();
    let fail_dir =
        std::env::temp_dir().join(format!("cadio-matrix-sku-fail-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fail_dir);
    assert!(export_configurations(sku_source, &fail_manifest, &[], &fail_dir).is_err());
    assert!(!fail_dir.exists(), "atomic refusal leaves no directory");
}

trait RulesHelper {
    fn rules_applied(self) -> Self;
}

impl RulesHelper for Part {
    fn rules_applied(self) -> Self {
        let extra = rules![
            min_wall(2.0),
            min_wall(2.0, 0.05),
            mass(50.0, 0.0027),
            envelope(50.0, 50.0, 20.0),
        ];
        let mut next = self.rule(rule![min_wall(2.0)]);
        for r in extra {
            next = next.rule(r);
        }
        next
    }
}

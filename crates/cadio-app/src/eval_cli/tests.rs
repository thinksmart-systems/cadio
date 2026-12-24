use super::*;

fn s(items: &[&str]) -> Vec<String> {
    items.iter().map(|v| (*v).to_owned()).collect()
}

#[test]
fn parse_animate_gif_and_fps_flags() {
    let parsed = parse_args(&s(&[
        "model.rs",
        "--animate-param",
        "angle=0..90:12:frames",
        "--animate-gif",
        "out/spin.gif",
    ]))
    .expect("valid animate-gif args");
    assert_eq!(parsed.animate_gif, Some(PathBuf::from("out/spin.gif")));
    assert_eq!(parsed.fps, 12);
    assert_eq!(parsed.animations.len(), 1);

    let custom_fps = parse_args(&s(&[
        "model.cadio",
        "--animate-mate",
        "m1=0..45:6:frames",
        "--animate-gif",
        "anim.gif",
        "--fps",
        "24",
    ]))
    .expect("valid custom fps");
    assert_eq!(custom_fps.animate_gif, Some(PathBuf::from("anim.gif")));
    assert_eq!(custom_fps.fps, 24);

    let missing_anim = parse_args(&s(&["model.rs", "--animate-gif", "out.gif"]));
    assert!(missing_anim.is_err());

    let zero_fps = parse_args(&s(&[
        "model.rs",
        "--animate-param",
        "a=0..1:2:out",
        "--fps",
        "0",
    ]));
    assert!(zero_fps.is_err());

    let too_high_fps = parse_args(&s(&[
        "model.rs",
        "--animate-param",
        "a=0..1:2:out",
        "--fps",
        "61",
    ]));
    assert!(too_high_fps.is_err());
}

#[test]
fn parse_check_motion_flags_are_repeatable() {
    let parsed = parse_args(&s(&[
        "model.rs",
        "--check-motion",
        "crank_deg=0..720:8",
        "--check-motion",
        "lift=0..10:4",
    ]))
    .expect("valid check-motion args");
    assert_eq!(parsed.motion_checks.len(), 2);
    assert_eq!(parsed.motion_checks[0].parameter, "crank_deg");
    assert_eq!(parsed.motion_checks[0].start, 0.0);
    assert_eq!(parsed.motion_checks[0].end, 720.0);
    assert_eq!(parsed.motion_checks[0].steps, 8);
    assert_eq!(parsed.motion_checks[1].parameter, "lift");

    assert!(parse_args(&s(&["model.rs", "--check-motion", "a=0..1:0"])).is_err());
    assert!(parse_args(&s(&["model.rs", "--check-motion", "a=0..1"])).is_err());
}

#[test]
fn parse_section_bare_and_animate_section_flags() {
    let bare = parse_args(&s(&[
        "model.rs",
        "--section",
        "z=2.5",
        "--animate-param",
        "angle=0..360:12:frames",
    ]))
    .expect("valid bare section");
    assert!(bare.sections.is_empty());
    assert_eq!(
        bare.active_section,
        Some(SectionPlaneSpec {
            axis: "z".to_owned(),
            offset: 2.5,
        })
    );

    let animate_section = parse_args(&s(&[
        "model.rs",
        "--animate-param",
        "angle=0..360:12:frames",
        "--animate-section",
        "x=-4",
        "--animate-gif",
        "cut.gif",
    ]))
    .expect("valid animate-section");
    assert_eq!(
        animate_section.active_section,
        Some(SectionPlaneSpec {
            axis: "x".to_owned(),
            offset: -4.0,
        })
    );

    let output =
        parse_args(&s(&["model.rs", "--section", "y=0:cut.png"])).expect("valid section output");
    assert_eq!(output.sections.len(), 1);
    assert_eq!(output.sections[0].out, Some(PathBuf::from("cut.png")));

    assert!(parse_args(&s(&["model.rs", "--animate-section", "w=0"])).is_err());
    assert!(parse_args(&s(&["model.rs", "--animate-section", "x=nan"])).is_err());
    assert!(parse_args(&s(&["model.rs", "--section", "z=0:"])).is_err());
}

#[test]
fn parse_camera_flag_with_optional_distance_scale() {
    let two = parse_args(&s(&["model.rs", "--camera", "30,20"])).expect("valid two-value camera");
    assert_eq!(
        two.camera,
        Some(CameraSpec {
            az_deg: 30.0,
            el_deg: 20.0,
            dist_scale: 1.0,
        })
    );

    let three = parse_args(&s(&["model.rs", "--camera", "-45,15.5,0.85"]))
        .expect("valid three-value camera");
    assert_eq!(
        three.camera,
        Some(CameraSpec {
            az_deg: -45.0,
            el_deg: 15.5,
            dist_scale: 0.85,
        })
    );

    for bad in [
        "45",
        "45,30,1,2",
        "a,30",
        "45,b",
        "45,30,0",
        "45,30,-1",
        "nan,30",
    ] {
        assert!(
            parse_args(&s(&["model.rs", "--camera", bad])).is_err(),
            "camera spec `{bad}` must be rejected"
        );
    }
}

#[test]
fn parse_strict_connectivity_flag() {
    let default_args = parse_args(&s(&["model.rs"])).expect("default args");
    assert!(!default_args.strict_connectivity);

    let strict = parse_args(&s(&[
        "model.rs",
        "--strict-interference",
        "--strict-connectivity",
    ]))
    .expect("strict args");
    assert!(strict.strict_interference);
    assert!(strict.strict_connectivity);
}

#[test]
fn parse_and_execute_export_3mf_preserves_materials_and_volume() {
    let parsed = parse_args(&s(&["model.rs", "--export-3mf", "out/part.3mf"]))
        .expect("valid --export-3mf flag");
    assert_eq!(parsed.export_3mf, Some(PathBuf::from("out/part.3mf")));

    let dir = std::env::temp_dir().join(format!("cadio-eval-3mf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let src_path = dir.join("two_parts.rs");
    let out_3mf = dir.join("two_parts.3mf");

    let dsl = r#"
use cadio_design::prelude::*;

pub fn red_block() -> Part {
    Part::new("red_block")
        .box_("body", 20.0, 10.0, 2.5, 2.5)
        .material(Material::AnodizedRed)
}

pub fn brass_pin() -> Part {
    Part::new("brass_pin")
        .cylinder("body", 4.0, 10.0)
        .material(Material::PolishedBrass)
        .placed(Placement::at(30.0, 0.0, 0.0))
}
"#;
    std::fs::write(&src_path, dsl).expect("write dsl");

    let args = parse_args(&[
        src_path.display().to_string(),
        "--export-3mf".to_owned(),
        out_3mf.display().to_string(),
    ])
    .expect("parse eval args");
    let _report = execute(&args).expect("execute eval --export-3mf");

    let model = cadio_exchange::read_3mf(&out_3mf).expect("read exported 3mf");
    assert_eq!(model.objects.len(), 2);
    assert_eq!(model.items.len(), 2);

    let colors: Vec<[u8; 3]> = model
        .objects
        .iter()
        .map(|obj| {
            obj.color_srgb
                .expect("material color preserved in <basematerials>")
        })
        .collect();
    assert_ne!(
        colors[0], colors[1],
        "AnodizedRed and PolishedBrass must preserve distinct sRGB base colors"
    );

    let total_vol: f64 = model
        .objects
        .iter()
        .map(|obj| {
            assert!(cadio_kernel::is_closed(&obj.triangles));
            cadio_kernel::mesh_volume(&obj.triangles)
        })
        .sum();
    let expected_vol = 20.0 * 10.0 * 5.0 + std::f64::consts::PI * 16.0 * 10.0;
    assert!(
        (total_vol - expected_vol).abs() / expected_vol < 1e-2,
        "3MF total volume {total_vol} vs expected {expected_vol}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn parse_strict_dfm_flag_and_execute_gate() {
    let default_args = parse_args(&s(&["model.rs"])).expect("default args");
    assert!(!default_args.strict_dfm);

    let parsed = parse_args(&s(&["model.rs", "--strict-dfm"])).expect("valid --strict-dfm flag");
    assert!(parsed.strict_dfm);

    let dir = std::env::temp_dir().join("cadio_eval_strict_dfm_test");
    let _ = std::fs::create_dir_all(&dir);

    // 1. Passing box with max_overhang + no_undercuts.
    let pass_path = dir.join("pass_box.rs");
    std::fs::write(
        &pass_path,
        r#"
use cadio_design::prelude::*;

pub fn box_part() -> Part {
    Part::new("box_part")
        .sketch(
            "body",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, 0.0], [20.0, 0.0], [20.0, 20.0], [0.0, 20.0]])
                .extrude(mm(5.0), 5.0),
        )
        .rule(Rule::max_overhang(deg(45.0), Axis::Z))
        .rule(Rule::no_undercuts([Axis::Z]))
}
"#,
    )
    .expect("write pass_box.rs");
    let pass_args = parse_args(&s(&[
        pass_path.to_str().expect("utf8 path"),
        "--strict-dfm",
    ]))
    .expect("parse pass args");
    let pass_report = execute(&pass_args).expect("execute pass_box.rs");
    assert_eq!(
        pass_report
            .get("dfm_violation_count")
            .and_then(|v| v.as_u64()),
        Some(0),
        "plain box must pass --strict-dfm: {pass_report}"
    );

    // 2. Failing sharp internal pocket with min_internal_fillet.
    let fail_path = dir.join("fail_pocket.rs");
    std::fs::write(
        &fail_path,
        r#"
use cadio_design::prelude::*;

pub fn pocket_part() -> Part {
    Part::new("pocket_part")
        .sketch(
            "stock",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]])
                .extrude(mm(7.5), 7.5),
        )
        .sketch(
            "pkt",
            Sketch::on(Plane::XY)
                .at(mm(5.0))
                .closed_loop([[8.0, 8.0], [22.0, 8.0], [22.0, 22.0], [8.0, 22.0]])
                .extrude(mm(5.0), 5.0),
        )
        .subtract("body", "stock", "pkt")
        .rule(Rule::min_internal_fillet(mm(2.0), Axis::Z))
}
"#,
    )
    .expect("write fail_pocket.rs");
    let fail_args = parse_args(&s(&[
        fail_path.to_str().expect("utf8 path"),
        "--strict-dfm",
    ]))
    .expect("parse fail args");
    let fail_report = execute(&fail_args).expect("execute fail_pocket.rs");
    assert!(
        fail_report
            .get("dfm_violation_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            >= 1,
        "sharp pocket must fail --strict-dfm: {fail_report}"
    );

    // 3. Failing part instantiated inside a DSL Assembly (source part hidden, occurrence `asm/pocket_part#1` visible).
    let asm_path = dir.join("fail_assembly.rs");
    std::fs::write(
        &asm_path,
        r#"
use cadio_design::prelude::*;

pub fn pocket_part() -> Part {
    Part::new("pocket_part")
        .sketch(
            "stock",
            Sketch::on(Plane::XY)
                .closed_loop([[0.0, 0.0], [30.0, 0.0], [30.0, 30.0], [0.0, 30.0]])
                .extrude(mm(7.5), 7.5),
        )
        .sketch(
            "pkt",
            Sketch::on(Plane::XY)
                .at(mm(5.0))
                .closed_loop([[8.0, 8.0], [22.0, 8.0], [22.0, 22.0], [8.0, 22.0]])
                .extrude(mm(5.0), 5.0),
        )
        .subtract("body", "stock", "pkt")
        .rule(Rule::min_internal_fillet(mm(2.0), Axis::Z))
}

pub fn housing_asm() -> Assembly {
    Assembly::new("housing_asm")
        .place("pocket_part", Placement::origin(), 1)
        .expect("place pocket_part")
}
"#,
    )
    .expect("write fail_assembly.rs");
    let asm_args = parse_args(&s(&[asm_path.to_str().expect("utf8 path"), "--strict-dfm"]))
        .expect("parse asm args");
    let asm_report = execute(&asm_args).expect("execute fail_assembly.rs");
    assert!(
        asm_report
            .get("dfm_violation_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0)
            >= 1,
        "assembly containing DFM-violating occurrence must fail --strict-dfm: {asm_report}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
